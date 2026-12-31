// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! What runs are being watched, what looks wrong, and what the API says.
use crate::control::{self, Control};
use crate::jobs::Jobs;
use crate::procs::{Sample, Watcher};
use crate::tasks::{self, RunFacts, Windows};
use monitor_core::gdi;
use monitor_core::history::{read_list, read_text, History};
use monitor_core::incidents::{append, Incidents};
use monitor_core::run::{Problem, Run, State as RunState};
use monitor_core::text::{self, clean, clean_names, median, now, span, stamp_iso, stamp_minute};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

const NO_WINDOW: u32 = 0x0800_0000;
const BELOW_NORMAL: u32 = 0x0000_4000;
const MARKERS: [&str; 8] = [
    "[time] ",
    "=== ",
    "test session starts",
    "   Compiling ",
    "[check] run: ",
    "npm ERR!",
    "error TS",
    "BUILD FAILED",
];

#[derive(Clone)]
pub struct Paths {
    pub data: PathBuf,
}

/// The files in a folder with a given ending.
fn files(folder: &Path, ending: &str) -> Vec<PathBuf> {
    std::fs::read_dir(folder)
        .map(|d| {
            d.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.to_string_lossy().ends_with(ending))
                .collect()
        })
        .unwrap_or_default()
}

fn folders(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder)
        .map(|d| {
            d.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect()
        })
        .unwrap_or_default()
}

fn modified(path: &Path) -> Option<f64> {
    text::epoch_of(std::fs::metadata(path).ok()?.modified())
}

/// config.json beside the data: every setting is optional.
#[derive(Default, Clone)]
pub struct Config {
    /// "owner/name": follow that repository's GitHub Actions runs (needs the gh tool, signed in).
    pub github_repo: String,
    /// A window for each task, opened by itself.  On unless "auto_windows" is false.
    pub auto_windows: bool,
    /// Install updates without asking.  Off unless "update_without_asking" is true.
    pub silent_updates: bool,
}

/// The profile for a log: of those whose folder is in its path, the most specific (longest) one; a tie goes to the first.
fn pick_profile<'a>(profiles: &'a [Profile], path_lowercase: &str) -> Option<&'a Profile> {
    let mut best: Option<&Profile> = None;
    for p in profiles {
        if !p.folder.is_empty()
            && path_lowercase.contains(&p.folder)
            && best.is_none_or(|b| p.folder.len() > b.folder.len())
        {
            best = Some(p);
        }
    }
    best
}

/// A run that stopped with an error: its step is the one that broke, not the one that would have come next.
fn state_stopped(r: &Run, reported_failed: bool) -> bool {
    r.state == RunState::Stopped || (r.state == RunState::Ended && reported_failed)
}

fn apply_profile(run: &mut Run, profile: Option<&Profile>) {
    match profile {
        Some(p) => {
            run.project = Some(p.name.clone());
            run.extra = p.errors.clone();
            run.plan = p.steps.clone();
            run.junit_file = p.junit.clone();
        }
        None => {
            run.project = None;
            run.extra.clear();
            run.plan.clear();
            run.junit_file = None;
        }
    }
}

/// The start of a log as plain bytes to look for markers in: a UTF-16 file (Windows PowerShell's) is read as it is written.
fn marker_text(head: &[u8]) -> Vec<u8> {
    let big = match head.get(..2) {
        Some([0xFF, 0xFE]) => false,
        Some([0xFE, 0xFF]) => true,
        _ => return head.to_vec(),
    };
    head[2..]
        .chunks_exact(2)
        .map(|p| {
            let (high, low) = if big { (p[0], p[1]) } else { (p[1], p[0]) };
            if high == 0 {
                low
            } else {
                b'?'
            }
        })
        .collect()
}

fn load_config(data: &Path) -> Config {
    let v: Value = read_text(&data.join("config.json"))
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let repo = v["github_repo"].as_str().unwrap_or("").to_string();
    Config {
        auto_windows: v["auto_windows"].as_bool().unwrap_or(true),
        silent_updates: v["update_without_asking"].as_bool().unwrap_or(false),
        github_repo: if repo.split('/').count() == 2 && !repo.starts_with('-') {
            repo
        } else {
            String::new()
        },
    }
}

/// One project the monitor knows: profiles.json beside the data.
#[derive(Default, Clone)]
struct Profile {
    name: String,
    /// A piece of the log path or build folder that means it is this project.
    folder: String,
    /// Extra folders whose *.log files are watched.
    logs: Vec<PathBuf>,
    errors: Vec<regex::Regex>,
    /// Its build steps in order, and a junit file its tests write.
    steps: Vec<String>,
    junit: Option<PathBuf>,
}

fn load_profiles(data: &Path) -> Vec<Profile> {
    let list: Value = read_text(&data.join("profiles.json"))
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let texts = |v: &Value| -> Vec<String> {
        v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    list.as_array()
        .into_iter()
        .flatten()
        .map(|p| Profile {
            name: p["name"].as_str().unwrap_or("").to_string(),
            folder: p["folder"].as_str().unwrap_or("").to_lowercase(),
            logs: texts(&p["logs"]).into_iter().map(PathBuf::from).collect(),
            // A pattern that does not compile is skipped, not fatal.
            errors: texts(&p["errors"])
                .iter()
                .filter_map(|e| regex::Regex::new(e).ok())
                .collect(),
            steps: texts(&p["steps"]),
            junit: p["junit"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(PathBuf::from),
        })
        .collect()
}

/// Keeps the monitor's own files from growing for ever.
fn tidy(data: &Path) {
    for name in [
        "incidents.jsonl",
        "incidents.md",
        "slow-log.md",
        "check-runs.log",
        "service.log",
    ] {
        let path = data.join(name);
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > 1_000_000) {
            if let Ok(bytes) = std::fs::read(&path) {
                let half = bytes.len() / 2;
                let start = bytes[half..]
                    .iter()
                    .position(|&b| b == b'\n')
                    .map_or(half, |i| half + i + 1);
                // Swapped in whole, so a reader never sees half a file.
                let spare = path.with_extension("trim");
                if std::fs::write(&spare, &bytes[start..]).is_ok() {
                    let _ = std::fs::rename(&spare, &path);
                }
            }
        }
    }
    for (folder, ending, keep) in [
        ("runs", ".log", 40),
        ("runs", ".err", 40),
        ("runs", ".done", 40),
        ("errors", ".txt", 40),
    ] {
        let mut list = files(&data.join(folder), ending);
        list.sort_by(|a, b| {
            modified(a)
                .unwrap_or(0.0)
                .total_cmp(&modified(b).unwrap_or(0.0))
        });
        for old in list.iter().take(list.len().saturating_sub(keep)) {
            let _ = std::fs::remove_file(old);
        }
    }
}

/// How far a run is, for its bar: a finished one is full, a broken one shows the steps it got through.
fn progress(run: &Value) -> f64 {
    match run["state"].as_str() {
        Some("passed") => 100.0,
        Some("running") => run["percent"].as_f64().unwrap_or(0.0),
        _ => {
            let steps = run["steps"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            let done = steps.iter().filter(|s| s["state"] == "done").count();
            100.0 * done as f64 / steps.len().max(1) as f64
        }
    }
}

const GAVE_UP: &str = "The run stopped without saying it finished (closed, killed or crashed).";

#[derive(Default)]
struct Github {
    /// The run typed into the box, or the one being followed by itself.
    typed: Option<String>,
    shown: Option<Value>,
    reported: Vec<String>,
    /// Counts each time a run is picked, even the same one again: a late answer for an earlier pick is dropped.
    picked: u64,
}

pub struct Monitor {
    pub paths: Paths,
    history: History,
    runs: BTreeMap<String, Run>,
    incidents: Incidents,
    alerts: Vec<(String, Value)>,
    notify: bool,
    pub demo: bool,
    sample: Sample,
    quiet_since: f64,
    busy_since: Option<f64>,
    first_look: bool,
    searched: f64,
    scratch: Vec<PathBuf>,
    github: Github,
    saved: BTreeMap<PathBuf, (f64, Value)>,
    profiles: Vec<Profile>,
    pub config: Config,
    pub jobs: Jobs,
    tidied: f64,
    pub windows: Windows,
    colours: Vec<(String, u32)>,
    /// Task windows open by themselves; off for demos, tests and side copies.
    pub auto_windows: bool,
    /// What the update check found, waiting for the user's yes.
    pub update: Option<String>,
    /// Runs Spine started for a connector, the names it gave them, and the windows it opened.
    pub control: Control,
}

pub struct Shared {
    monitor: Mutex<Monitor>,
    version: Mutex<u64>,
    changed: Condvar,
}

impl Shared {
    pub fn new(monitor: Monitor) -> Arc<Shared> {
        Arc::new(Shared {
            monitor: Mutex::new(monitor),
            version: Mutex::new(0),
            changed: Condvar::new(),
        })
    }

    /// A panic in one request must not take the monitor down with it.
    pub fn lock(&self) -> MutexGuard<'_, Monitor> {
        self.monitor.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The monitor if nobody is using it just now.  For answers that must never wait (health).
    pub fn try_lock(&self) -> Option<MutexGuard<'_, Monitor>> {
        match self.monitor.try_lock() {
            Ok(guard) => Some(guard),
            Err(std::sync::TryLockError::Poisoned(p)) => Some(p.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => None,
        }
    }

    pub fn push(&self) {
        *self.version.lock().unwrap_or_else(|p| p.into_inner()) += 1;
        self.changed.notify_all();
    }

    /// Waits up to 15 s for something newer than `seen`.
    pub fn wait(&self, seen: u64) -> u64 {
        self.wait_for(seen, Duration::from_secs(15))
    }

    /// Waits at most `long` for something newer than `seen`; no polling, the monitor wakes it when anything changed.
    pub fn wait_for(&self, seen: u64, long: Duration) -> u64 {
        let guard = self.version.lock().unwrap_or_else(|p| p.into_inner());
        if *guard != seen {
            return *guard;
        }
        let (guard, _) = self
            .changed
            .wait_timeout(guard, long)
            .unwrap_or_else(|p| p.into_inner());
        *guard
    }

    pub fn version(&self) -> u64 {
        *self.version.lock().unwrap_or_else(|p| p.into_inner())
    }
}

pub fn toast(title: &str, body: &str) {
    let script = "Add-Type -AssemblyName System.Windows.Forms,System.Drawing;\
        $n=New-Object Windows.Forms.NotifyIcon;$n.Icon=[Drawing.SystemIcons]::Warning;$n.Visible=$true;\
        $n.ShowBalloonTip(15000,$env:BM_TITLE,$env:BM_TEXT,'Warning');Start-Sleep 12;$n.Dispose()";
    let _ = Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", script])
        .env("BM_TITLE", text::cut(&clean_names(title), 60))
        .env("BM_TEXT", text::cut(&clean_names(body), 240))
        .creation_flags(NO_WINDOW | BELOW_NORMAL)
        .spawn();
}

impl Monitor {
    pub fn new(paths: Paths, notify: bool, demo: bool) -> Monitor {
        let _ = std::fs::create_dir_all(&paths.data);
        let history = History::load(&paths.data.join("history.json"), true);
        let config = load_config(&paths.data);
        let jobs = Jobs::load(&paths.data);
        let windows = Windows::new(
            read_text(&paths.data.join("windows-closed.json"))
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default(),
        );
        Monitor {
            windows,
            colours: vec![],
            auto_windows: false,
            update: None,
            control: Control::load(&paths.data),
            incidents: Incidents::load(&paths.data),
            paths,
            history,
            runs: BTreeMap::new(),
            alerts: vec![],
            notify,
            demo,
            sample: Sample::default(),
            quiet_since: now(),
            busy_since: None,
            first_look: true,
            searched: 0.0,
            scratch: vec![],
            github: Github::default(),
            saved: BTreeMap::new(),
            profiles: vec![],
            config,
            jobs,
            tidied: 0.0,
        }
    }

    fn add_incident(&mut self, run_id: &str, log: &str, p: &Problem, quiet: bool) {
        if let Some((title, body)) = self.incidents.add(run_id, log, p) {
            if self.notify && !quiet {
                toast(&title, &body);
            }
        }
    }

    // ---- finding and reading runs -------------------------------------------
    fn candidates(&mut self) -> Vec<PathBuf> {
        if self.demo {
            return files(&self.paths.data.join("runs"), ".log");
        }
        let mut found = vec![];
        found.extend(
            read_list(&self.paths.data.join("watch.txt"))
                .into_iter()
                .map(PathBuf::from),
        );
        for profile in &self.profiles {
            for folder in &profile.logs {
                found.extend(
                    files(folder, ".log")
                        .into_iter()
                        .filter(|p| modified(p).is_some_and(|m| now() - m < 172_800.0)),
                );
            }
        }
        found.extend(files(&self.paths.data.join("runs"), ".log"));
        // Claude sessions often log a build into their own scratch folder.
        if now() - self.searched >= 30.0 {
            self.searched = now();
            let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
            let claude = Path::new(&local).join("Temp").join("claude");
            self.scratch = folders(&claude)
                .iter()
                .flat_map(|a| folders(a))
                .flat_map(|b| files(&b.join("scratchpad"), ".log"))
                .collect();
        }
        for path in &self.scratch {
            if self.runs.contains_key(path.to_string_lossy().as_ref()) {
                found.push(path.clone());
                continue;
            }
            let window = if self.first_look { 172_800.0 } else { 300.0 };
            if modified(path).is_none_or(|m| now() - m >= window) {
                continue;
            }
            let mut head = vec![];
            if std::fs::File::open(path)
                .and_then(|f| f.take(12_000).read_to_end(&mut head))
                .is_ok()
                && {
                    let head = marker_text(&head);
                    MARKERS
                        .iter()
                        .any(|m| head.windows(m.len()).any(|w| w == m.as_bytes()))
                }
            {
                found.push(path.clone());
            }
        }
        found
    }

    fn discover(&mut self) {
        let at = now();
        self.profiles = load_profiles(&self.paths.data);
        self.config = load_config(&self.paths.data);
        // Every few minutes, and at once when run logs pile up: a day of many small runs must not leave thousands of files.
        let crowded = files(&self.paths.data.join("runs"), ".log").len() > 80;
        if (at - self.tidied > 300.0 || (crowded && at - self.tidied > 20.0)) && !self.demo {
            self.tidied = at;
            tidy(&self.paths.data);
            // A finished run whose log has been tidied away is no longer looked after.
            self.runs.retain(|key, run| {
                run.state == RunState::Running
                    || run.ended.is_none_or(|e| at - e < 600.0)
                    || Path::new(key).exists()
            });
        }
        for path in self.candidates() {
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            let changed = [path.clone(), path.with_extension("err")]
                .iter()
                .filter_map(|p| modified(p))
                .fold(0.0, f64::max);
            let Some(mut created) = text::epoch_of(meta.created()) else {
                continue;
            };
            let key = path.to_string_lossy().replace('/', "\\");
            let old = self.runs.get(&key);
            if old.is_some_and(|o| (o.created - created).abs() < 2.0 && meta.len() >= o.out.offset)
            {
                // A profile added or changed while the run is open applies to what it writes from now on.
                let chosen = pick_profile(&self.profiles, &key.to_lowercase()).cloned();
                if let Some(run) = self.runs.get_mut(&key) {
                    apply_profile(run, chosen.as_ref());
                }
                continue;
            }
            if at - changed > 48.0 * 3600.0 {
                continue;
            }
            if old.is_some() {
                created = at; // the file was started again
            }
            if self.demo {
                created -= std::env::var("SPINE_BACKDATE")
                    .ok()
                    .and_then(|v| v.parse::<f64>().ok())
                    .unwrap_or(0.0);
            }
            let mut run = Run::new(&path, Some(created));
            run.quiet = at - changed > 600.0;
            apply_profile(&mut run, pick_profile(&self.profiles, &key.to_lowercase()));
            // Two logs of the same name started in the same second would share an id: the second takes the folder's mark.
            if self.runs.iter().any(|(k, r)| *k != key && r.id == run.id) {
                run.id = format!("{}-{:04x}", run.id, crate::control::fnv(&key) & 0xffff);
            }
            self.runs.insert(key, run);
        }
        self.first_look = false;
        self.settle_cancelled();
    }

    fn read_logs(&mut self) -> bool {
        let mut any = false;
        let keys: Vec<String> = self.runs.keys().cloned().collect();
        for key in keys {
            let Some(run) = self.runs.get_mut(&key) else {
                continue;
            };
            let mut was = run.state;
            let first = run.backlog;
            any |= run.read(&self.history, now());
            // A pass taken back by later output is a new end: say it, and keep the corrected run.
            if std::mem::take(&mut run.revoked) {
                was = RunState::Running;
            }
            if std::mem::take(&mut run.reopened) {
                was = RunState::Running; // so that ending again in this same read still counts
                self.incidents
                    .withdraw(&run.id, GAVE_UP, "(it was still running)");
                any = true;
            }
            let mut pending = std::mem::take(&mut run.pending);
            // Stopped on request: over, and what it printed on the way out is not a failure to be told about.
            let entry = hex_of(&run.path).and_then(|h| self.control.entry(&h));
            let asked = matches!(run.state, RunState::Stopped | RunState::Ended)
                && entry.is_some_and(|s| {
                    s.ended_by_request(modified(&run.path.with_extension("done")))
                });
            if asked {
                run.state = RunState::Ended;
                pending.clear();
            } else if run.state == RunState::Running && entry.is_some_and(|s| s.stopping(now())) {
                // Not known yet whether these are its last words: told as soon as the stop turns out not to have worked.
                run.pending = std::mem::take(&mut pending);
            }
            let (id, quiet, state) = (run.id.clone(), first && run.quiet, run.state);
            for p in &pending {
                self.add_incident(&id, &key, p, quiet);
                any = true;
            }
            if was == RunState::Running && state != RunState::Running {
                // A short run can end before the first look: it still counts, if it ended just now.
                let fresh = self
                    .runs
                    .get(&key)
                    .is_some_and(|r| r.receipted && now() - r.last_output < 180.0);
                self.finish(&key, (!first || fresh) && !asked);
                self.keep(&key);
                any = true;
            }
        }
        any
    }

    fn finish(&mut self, key: &str, watched: bool) {
        let Some(run) = self.runs.get(key) else {
            return;
        };
        let own = alert_key(&run.id, "");
        self.alerts.retain(|(k, _)| !k.starts_with(&own));
        if !watched {
            return;
        }
        let data = self.paths.data.clone();
        let _ = std::fs::write(
            data.join("slow-report.md"),
            clean_names(&run.slow_report(&self.history)),
        );
        let replay = run
            .path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("replay-"));
        if matches!(run.state, RunState::Passed | RunState::Stopped) && !replay {
            run.record(&mut self.history);
        }
        let ended = run.ended.unwrap_or_else(now);
        append(
            &data.join("check-runs.log"),
            &format!(
                "{} {} {} in {}; {} tests run, {} failed\n",
                stamp_minute(ended),
                run.state.name().to_uppercase(),
                run.kind,
                span(ended - run.created),
                run.counts().0,
                run.counts().1
            ),
        );
        if run.state != RunState::Passed {
            let folder = data.join("errors");
            let _ = std::fs::create_dir_all(&folder);
            let name: String = stamp_iso(ended)
                .chars()
                .filter(|c| *c != '-' && *c != ':')
                .map(|c| if c == 'T' { '-' } else { c })
                .collect();
            // Two runs ending in the same second keep their own summaries.
            let own: String = run
                .id
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' {
                        c
                    } else {
                        '_'
                    }
                })
                .take(60)
                .collect();
            let _ = std::fs::write(
                folder.join(format!("{name}-{own}.txt")),
                clean_names(&run.summary_text()),
            );
        }
    }

    /// Keep a finished run so it can be opened later, after its log is gone.
    fn keep(&mut self, key: &str) {
        let Some(run) = self.runs.get(key) else {
            return;
        };
        if run.times.is_empty() && run.counts().0 == 0 {
            return;
        }
        let folder = self.paths.data.join("saved-runs");
        let _ = std::fs::create_dir_all(&folder);
        let _ = std::fs::write(
            folder.join(format!("{}.json", run.id)),
            run.view(&self.history, now()).to_string(),
        );
        let mut saved = files(&folder, ".json");
        saved.sort_by(|a, b| {
            modified(a)
                .unwrap_or(0.0)
                .total_cmp(&modified(b).unwrap_or(0.0))
        });
        for old in saved.iter().take(saved.len().saturating_sub(40)) {
            let _ = std::fs::remove_file(old);
        }
    }

    // ---- abnormal behaviour -------------------------------------------------
    /// Something is being built or tested right now.
    pub fn busy(&self) -> bool {
        self.active().is_some() || !self.sample.tree.is_empty()
    }

    fn active(&self) -> Option<String> {
        self.runs
            .iter()
            .filter(|(_, r)| r.state == RunState::Running)
            .max_by(|a, b| a.1.last_output.total_cmp(&b.1.last_output))
            .map(|(k, _)| k.clone())
    }

    fn check(&mut self, sample: Sample) {
        let at = now();
        self.sample = sample.clone();
        let tree = &sample.tree;
        if tree.is_empty() || sample.tree_cores > 0.15 || sample.tree_io_kb > 64 {
            self.quiet_since = at;
        }
        let keys: Vec<String> = if self.demo {
            vec![]
        } else {
            self.runs.keys().cloned().collect()
        };
        for key in keys {
            let Some(run) = self.runs.get_mut(&key) else {
                continue;
            };
            let silent = run.silence(at);
            // Bytes still waiting to be read may hold the very line that says how it went: judge nothing yet.
            if run.unread() {
                continue;
            }
            // Over: nothing is running, or the log has been quiet for half an hour.
            // A run that has spoken again after being given up on gets the half hour.
            // A build tool can be writing to this log if it was already running when the log was made, or began while the
            // log was still being written (the next step of a chained build).  One that began long after the log went quiet
            // (another build, opened later) is no reason to go on calling it running.
            let writers = tree
                .iter()
                .filter(|p| {
                    let began = at - p.age as f64;
                    could_have_written(began, run.created) || began <= run.last_output + 120.0
                })
                .count();
            let over = (writers == 0 && silent > 120.0 && !run.woke) || silent > 1800.0;
            // A wrapped run ends with its receipt; without one only the death of the wrapper ends it.
            // Windows gives a dead process's number to a new one: only one older than the log is the wrapper.
            let alive = run.wrapper != 0
                && monitor_core::win::Process::query(run.wrapper).is_some_and(|p| {
                    p.alive() && could_have_written(p.usage().created, run.created)
                });
            // One that wrote again after being given up on has a writer, whatever became of its wrapper.
            let held = run.receipted
                && (silent < 5.0 || alive || ((run.wrapper == 0 || run.woke) && silent < 1800.0));
            let over = if run.receipted { !held } else { over };
            // A receipt on disk is read on the next look; it must not be pre-empted here.
            if run.state != RunState::Running
                || !over
                || (run.receipted && run.receipt_ready() && silent < 900.0)
            {
                continue;
            }
            let summary = run.summary[run.summary.len().saturating_sub(2)..].join(" ");
            let mut report = None;
            // A wrapped run without its receipt was killed or crashed: never a pass, whatever it printed.
            if !run.receipted && !run.timed() && !summary.is_empty() {
                run.state = run.verdict_from_log();
                // Words alone can prove a pass only once nothing is left running to add to them.
                if run.state == RunState::Passed && writers > 0 {
                    run.state = RunState::Ended;
                }
            } else {
                run.state = RunState::Ended;
                // A reopened run only ends after half an hour, and must still be reported then.
                if !run.quiet && (silent < 900.0 || run.woke) && !self.incidents.failed(&run.id) {
                    let mut lines = run.key_lines();
                    if lines.is_empty() {
                        lines = run.recent_lines();
                    }
                    lines.truncate(15);
                    report = Some(Problem {
                        category: "stopped".into(),
                        severity: "error".into(),
                        step: run.current_stage(),
                        reason: GAVE_UP.into(),
                        next: "Start it again; if it happens twice, paste this to Claude.".into(),
                        lines,
                        resolve: None,
                    });
                }
            }
            run.ended = Some(run.last_output);
            // A run its own words proved passed or failed is finished.
            run.gave_up = run.state == RunState::Ended;
            let id = run.id.clone();
            if let Some(p) = report {
                self.add_incident(&id, &key, &p, false);
            }
            self.finish(&key, false);
            self.keep(&key);
        }
        let Some(key) = self.active() else {
            self.check_unlogged(&sample);
            return;
        };
        self.alerts.retain(|(k, _)| !k.starts_with("unlogged|"));
        let Some(run) = self.runs.get_mut(&key) else {
            return;
        };
        if !tree.is_empty() {
            run.cpu.push(sample.cpu.max(0) as u32);
            let extra = run.cpu.len().saturating_sub(2000);
            run.cpu.drain(..extra);
        }
        let quiet = at - run.last_output;
        let id = run.id.clone();
        let o = run.outlook(&self.history, at);
        let rebuilding = !run.crate_name.is_empty() && run.crates > 5.max(self.history.crates / 2);
        if quiet > 180.0 && at - self.quiet_since > 180.0 && !tree.is_empty() {
            self.alert(
                &id,
                "hung",
                &format!(
                    "Looks stuck: nothing written and no work for {}.",
                    span(quiet)
                ),
                "likely hung (a window waiting for an answer, or a frozen test)",
                "Wait two more minutes; if nothing moves, stop the run and start it again.",
            );
        } else {
            let gone = alert_key(&id, "hung");
            self.alerts.retain(|(k, _)| *k != gone);
        }
        if let Some(usual) = o.usual.filter(|u| *u > 0.0) {
            if o.in_stage > 1.5 * usual && o.in_stage - usual > 30.0 {
                let other = if sample.other.is_empty() {
                    "another program".into()
                } else {
                    sample.other.clone()
                };
                let (cause, fix) = if sample.cpu > 80
                    && (sample.tree_cpu as f64) < sample.cpu as f64 / 2.0
                {
                    (
                        format!(
                            "busy PC: {other} is using {}% of the processor",
                            sample.other_cpu
                        ),
                        format!("Close or pause {other} until the build is done."),
                    )
                } else if rebuilding {
                    (
                        "many crates are being compiled again".into(),
                        "Normal after a toolchain or dependency change.".into(),
                    )
                } else if sample.tree_cores < 0.5 && sample.tree_io_kb > 500 {
                    (
                        "waiting on the disk (antivirus scanning can do this)".into(),
                        "Let it finish; check for a scan running.".into(),
                    )
                } else {
                    let fix = "If it happens every time, look at what changed in this step.";
                    (
                        "the step itself has more work or slower code; the PC is not busy".into(),
                        fix.to_string(),
                    )
                };
                let text = format!(
                    "{} is taking {}, usually {}.",
                    o.current,
                    span(o.in_stage),
                    span(usual)
                );
                self.alert(&id, &format!("slow {}", o.current), &text, &cause, &fix);
            }
        }
        let big = tree.iter().max_by_key(|p| p.mb);
        if let Some(big) = big.filter(|b| {
            (b.mb > 6000 && sample.memory > 80) || (sample.memory > 93 && sample.tree_mb > 3000)
        }) {
            let text = format!(
                "Memory is running out: {} uses {} MB (PC memory {}% full).",
                big.what, big.mb, sample.memory
            );
            self.alert(
                &id,
                "ram",
                &text,
                "runaway memory use",
                "Close other big programs; if it keeps growing, stop the run.",
            );
        }
        if sample.cpu > 85 && sample.other_cpu > 35 {
            let since = *self.busy_since.get_or_insert(at);
            if at - since > 60.0 {
                let text = format!(
                    "Something else is using the PC: {} ({}% of the processor).",
                    sample.other, sample.other_cpu
                );
                let fix = format!("Close or pause {} for a faster build.", sample.other);
                self.alert(&id, "busy", &text, "busy PC", &fix);
            }
        } else {
            self.busy_since = None;
            let gone = alert_key(&id, "busy");
            self.alerts.retain(|(k, _)| *k != gone);
        }
    }

    /// A build or test that is running but writes no log the monitor can see.
    fn unlogged(&self) -> Option<Value> {
        let tree = &self.sample.tree;
        if tree.is_empty() || self.active().is_some() {
            return None;
        }
        let named: Vec<_> = tree
            .iter()
            .filter(|p| !p.what.to_lowercase().ends_with(".exe"))
            .collect();
        let pool: Vec<_> = if named.is_empty() {
            tree.iter().collect()
        } else {
            named
        };
        let top = pool.iter().max_by_key(|p| p.age)?;
        let step = [
            ("PyInstaller", "PyInstaller"),
            ("Inno Setup", "Inno Setup"),
            ("tests", "tests"),
        ]
        .iter()
        .find(|(word, _)| top.what.contains(word))
        .map_or("", |(_, s)| s);
        let usual = if step.is_empty() {
            None
        } else {
            median(&self.history.samples("build", step))
        };
        Some(json!({"what": top.what, "age": top.age, "step": step, "usual": usual}))
    }

    fn check_unlogged(&mut self, sample: &Sample) {
        let Some(found) = self.unlogged() else {
            self.alerts.retain(|(k, _)| !k.starts_with("unlogged|"));
            return;
        };
        let age = found["age"].as_f64().unwrap_or(0.0);
        let what = found["what"].as_str().unwrap_or("").to_string();
        let step = found["step"].as_str().unwrap_or("").to_string();
        if let Some(usual) = found["usual"].as_f64().filter(|u| *u > 0.0) {
            if age > 1.5 * usual && age - usual > 30.0 {
                let cause = if sample.cpu > 80 && (sample.tree_cpu as f64) < sample.cpu as f64 / 2.0
                {
                    format!("busy PC: {} is using it", sample.other)
                } else {
                    "the step itself has more work or slower code; the PC is not busy".into()
                };
                let fix = "If it happens every time, look at what changed.";
                let text = format!("{what} has run for {}, usually {}.", span(age), span(usual));
                self.alert("unlogged", &format!("slow {step}"), &text, &cause, fix);
            }
        }
        if now() - self.quiet_since > 180.0 {
            let text = format!(
                "{what} looks stuck: no work for {}.",
                span(now() - self.quiet_since)
            );
            self.alert(
                "unlogged",
                "hung",
                &text,
                "likely hung",
                "Stop it and start it again.",
            );
        } else {
            self.alerts.retain(|(k, _)| k != "unlogged|hung");
        }
    }

    fn alert(&mut self, run: &str, key: &str, what: &str, cause: &str, fix: &str) {
        let full = alert_key(run, key);
        let value = clean(
            json!({"run": run, "kind": key.split_whitespace().next(), "text": what, "cause": cause, "fix": fix}),
        );
        match self.alerts.iter_mut().find(|(k, _)| *k == full) {
            Some(entry) => entry.1 = value,
            None => {
                self.alerts.push((full, value));
                let line = format!("{} {what} Cause: {cause}. Fix: {fix}", stamp_minute(now()));
                append(
                    &self.paths.data.join("slow-log.md"),
                    &format!("- {}\n", clean_names(&line)),
                );
            }
        }
    }

    // ---- tasks and their windows --------------------------------------------
    pub fn tasks(&mut self) -> Vec<Value> {
        let at = now();
        let facts: Vec<RunFacts> = self
            .runs
            .values()
            .filter(|r| {
                let failed = r.state == RunState::Stopped
                    || r.state == RunState::Unsure
                    || (r.state == RunState::Ended && self.incidents.failed(&r.id));
                !r.quiet
                    && (r.state == RunState::Running
                        || at - r.last_output < if failed { 7200.0 } else { 600.0 })
            })
            .map(|r| RunFacts {
                id: r.id.clone(),
                session: r.session.clone(),
                title: hex_of(&r.path)
                    .and_then(|h| self.control.labels.get(&h).cloned())
                    .or_else(|| r.title.clone())
                    .or_else(|| r.project.clone())
                    .or_else(|| r.task.clone())
                    .or_else(|| r.path.file_stem().map(|s| s.to_string_lossy().into_owned()))
                    .unwrap_or_default(),
                running: r.state == RunState::Running,
                // A run that went quiet with an error reported did not just end.
                state: if r.state == RunState::Ended && self.incidents.failed(&r.id) {
                    "stopped"
                } else {
                    r.state.name()
                },
                percent: progress(&r.snapshot(&self.history, at)),
                elapsed: tasks::run_seconds(r.created, r.ended, at),
                step: if state_stopped(r, self.incidents.failed(&r.id)) {
                    r.failed_step()
                } else {
                    r.current_stage()
                },
                last: r.last_output,
            })
            .collect();
        let mut list = tasks::list(&facts, &self.jobs.view(at), at);
        tasks::assign(&mut list, &mut self.colours);
        list
    }

    /// The tasks whose windows should open now: the ones a connector asked for by name, then those that open by themselves.
    fn open_windows(&mut self) -> Vec<(String, usize, String)> {
        let mut out = self.requested_windows();
        if self.auto_windows && self.config.auto_windows {
            let tasks = self.tasks();
            let (fresh, changed) = self.windows.tick(&tasks, now());
            if changed {
                self.keep_closed();
            }
            for (key, place) in fresh {
                let label = tasks
                    .iter()
                    .find(|t| t["key"] == key.as_str())
                    .and_then(|t| t["title"].as_str())
                    .unwrap_or("");
                out.push((key.clone(), place, window_title(&key, label)));
            }
        }
        out
    }

    fn keep_closed(&self) {
        let _ = std::fs::write(
            self.paths.data.join("windows-closed.json"),
            json!(self.windows.closed).to_string(),
        );
    }

    /// A run that was stopped on request will never write its end: it is over now, and not a failure.
    pub fn settle_cancelled(&mut self) {
        let gone: Vec<crate::control::Started> = self
            .control
            .table
            .iter()
            .filter(|s| s.cancelled)
            .cloned()
            .collect();
        for run in self.runs.values_mut() {
            // One that had failed before the stop has its end in its log, and is read like any other.
            let done = modified(&run.path.with_extension("done"));
            if run.state == RunState::Running
                && hex_of(&run.path)
                    .is_some_and(|h| gone.iter().any(|s| s.id == h && s.ended_by_request(done)))
            {
                run.state = RunState::Ended;
                run.ended = Some(now());
            }
        }
    }

    /// The run of this number (the last 16 hex digits of its log's name), if it has been seen.
    fn run_numbered(&self, hex: &str) -> Option<&Run> {
        self.runs
            .values()
            .find(|r| hex_of(&r.path).as_deref() == Some(hex))
    }

    /// Windows that `run_start` asked for as soon as the run shows up, whatever the automatic setting says.
    fn requested_windows(&mut self) -> Vec<(String, usize, String)> {
        let wanted: Vec<(String, f64)> = self
            .control
            .table
            .iter()
            .filter(|s| s.window && !s.cancelled)
            .map(|s| (s.id.clone(), s.at))
            .collect();
        if wanted.is_empty() {
            return vec![];
        }
        let tasks = self.tasks();
        let (at, mut out) = (now(), vec![]);
        for (id, since) in wanted {
            let run = self.run_numbered(&id).map(|r| r.id.clone());
            let task = run.and_then(|run| tasks.iter().find(|t| t["run"] == run.as_str()));
            match task {
                Some(task) => {
                    let key = task["key"].as_str().unwrap_or("").to_string();
                    if !key.is_empty() && !self.windows.is_live(&key) {
                        let place = self.windows.open_now(&key, at);
                        self.keep_closed();
                        let label = task["title"].as_str().unwrap_or("");
                        out.push((key.clone(), place, window_title(&key, label)));
                    }
                    self.control.window_done(&id);
                }
                // A run that never showed up within a minute is not going to.
                None if at - since > 60.0 => self.control.window_done(&id),
                None => {}
            }
        }
        out
    }

    /// One run as a connector wants it: short, with the first error and what the window is doing.
    pub fn run_brief(&mut self, hex: &str) -> Value {
        let at = now();
        let started = self.control.entry(hex).cloned();
        let Some(r) = self.run_numbered(hex) else {
            let state = match &started {
                Some(s) if s.cancelled => "cancelled",
                Some(s) if at - s.at < 30.0 || crate::control::wrapper_alive(s) => "starting",
                Some(_) => "lost",
                None => "unknown",
            };
            return json!({"run": hex, "state": state});
        };
        let broke = self.incidents.failed(&r.id);
        let snap = r.snapshot(&self.history, at);
        let done_at = modified(&r.path.with_extension("done"));
        // While a stop is still going on the run may already have ended because of it.
        let asked = started.as_ref().is_some_and(|s| {
            (s.cancelled || r.state != RunState::Running) && s.ended_by_request(done_at)
        });
        let state = if asked {
            "cancelled"
        } else {
            match r.state {
                RunState::Running => "running",
                RunState::Passed => "passed",
                RunState::Stopped => "failed",
                RunState::Unsure => "unsure",
                RunState::Ended if broke => "failed",
                RunState::Ended => "ended",
            }
        };
        let done: Value = read_text(&r.path.with_extension("done"))
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        let first_error = self
            .incidents
            .list
            .iter()
            .find(|i| i["run"] == r.id.as_str() && i["severity"] == "error")
            .cloned()
            .or_else(|| {
                let d = r.view(&self.history, at)["diagnosis"].clone();
                (!d.is_null() && state != "passed").then_some(d)
            });
        let (id, percent) = (r.id.clone(), progress(&snap));
        // A command that only exits with a code leaves the monitor no lines to show: the end of what it wrote will do.
        let first_error = first_error.map(|mut e| {
            if e["lines"].as_array().is_none_or(Vec::is_empty) {
                let ends = [r.path.clone(), r.path.with_extension("err")]
                    .iter()
                    .flat_map(|p| tail_lines(p, 6))
                    .collect::<Vec<_>>();
                e["lines"] = json!(ends);
            }
            e
        });
        let mut out = json!({
            "run": hex, "state": state, "exit": done["exit"], "seconds": snap["elapsed"], "percent": percent,
            "step": snap["step"], "tests": snap["tests"], "first_error": first_error,
            "stalls": self.alerts.iter().filter(|(k, _)| k.starts_with(&alert_key(&id, ""))).map(|(_, v)| v["kind"].clone()).collect::<Vec<_>>(),
        });
        let key = self
            .tasks()
            .into_iter()
            .find(|t| t["run"] == id.as_str())
            .and_then(|t| t["key"].as_str().map(str::to_string));
        out["window"] = json!(key.is_some_and(|k| self.windows.is_live(&k)));
        clean(out)
    }

    /// The tasks and which of them have a window, for a connector: no paths, no commands.
    pub fn control_tasks(&mut self) -> Value {
        let tasks = self.tasks();
        let list: Vec<Value> = tasks
            .iter()
            .map(|t| {
                let key = t["key"].as_str().unwrap_or("");
                let hex = t["run"]
                    .as_str()
                    .and_then(|id| self.runs.values().find(|r| r.id == id))
                    .and_then(|r| hex_of(&r.path));
                json!({"run": hex, "key": key, "title": t["title"], "state": t["state"], "percent": t["percent"],
                       "step": t["now"], "window": self.windows.is_live(key)})
            })
            .collect();
        json!({"tasks": list, "started": self.control.started_json(now())})
    }

    /// Opens, raises or closes the window of a run or task, by the run's number or the task's key.
    pub fn window_action(&mut self, action: &str, target: &str) -> Value {
        let at = now();
        let tasks = self.tasks();
        let by_run = |hex: &str| {
            self.run_numbered(hex)
                .map(|r| r.id.clone())
                .and_then(|id| tasks.iter().find(|t| t["run"] == id.as_str()))
        };
        let task = if control::valid_id(target) {
            by_run(target)
        } else {
            tasks.iter().find(|t| t["key"] == target)
        };
        let Some(task) = task else {
            return json!({"ok": false, "window": "none", "why": "no_such_task"});
        };
        let key = task["key"].as_str().unwrap_or("").to_string();
        let label = task["title"].as_str().unwrap_or("").to_string();
        // Found by the mark at the end of its title, which does not change when the words before it do.
        let mark = window_mark(&key);
        let found = gdi::Title::Ends(&mark);
        let up = self.windows.is_live(&key);
        let said = match action {
            "open" if up => "already",
            "open" => {
                let place = self.windows.open_now(&key, at);
                self.keep_closed();
                spawn_window(&key, place, &window_title(&key, &label));
                "opened"
            }
            "focus" if up && gdi::raise_quietly("SpineWindow", &found) => "raised",
            "focus" => "none",
            "close" => {
                // A window that is up but cannot be found is not closed, and must not be said to be.
                if up && !gdi::close_titled("SpineWindow", &found) {
                    return json!({"ok": false, "window": "none", "why": "window_not_found"});
                }
                self.windows.close_now(&key);
                self.keep_closed();
                if up {
                    "closed"
                } else {
                    "none"
                }
            }
            _ => return json!({"ok": false, "why": "bad_action"}),
        };
        json!({"ok": said != "none" || action == "close", "window": said})
    }

    /// Everything one task's window shows; asking is also how the window says it is still there.
    pub fn task_view(&mut self, value: &str) -> Value {
        // "key&place=N": the window also says where it is, so a restarted monitor does not cover it.
        let (key, place) = value.split_once("&place=").unwrap_or((value, ""));
        self.windows.seen(key, now());
        if let Ok(place) = place.parse() {
            self.windows.at(key, place);
        }
        let task = self.tasks().into_iter().find(|t| t["key"] == key);
        let run = task
            .as_ref()
            .and_then(|t| t["run"].as_str())
            .unwrap_or("")
            .to_string();
        let mut view = self.view(&run);
        if run.is_empty() {
            view["run"] = Value::Null;
        }
        if let Some(jobs) = view["jobs"].as_array_mut() {
            jobs.retain(|j| j["session"] == key);
        }
        view["task"] = clean(task.unwrap_or(Value::Null));
        // Only this task's own warnings and past runs.
        let mine: Vec<&Run> = self
            .runs
            .values()
            .filter(|r| r.session == key || r.id == run)
            .collect();
        let alerts: Vec<Value> = self
            .alerts
            .iter()
            .filter(|(k, _)| mine.iter().any(|r| k.starts_with(&alert_key(&r.id, ""))))
            .map(|(_, v)| v.clone())
            .collect();
        view["alerts"] = clean(json!(alerts));
        if let Some(history) = view["history"].as_array_mut() {
            history.retain(|h| mine.iter().any(|r| h["id"] == r.id.as_str()));
        }
        view
    }

    // ---- what the API says --------------------------------------------------
    fn shown(&self) -> Option<String> {
        self.active().or_else(|| {
            self.runs
                .iter()
                .max_by(|a, b| a.1.last_output.total_cmp(&b.1.last_output))
                .map(|(k, _)| k.clone())
        })
    }

    fn alert_list(&self) -> Vec<Value> {
        self.alerts.iter().map(|(_, v)| v.clone()).collect()
    }

    fn pc(&self) -> Value {
        if self.sample.sampled {
            json!({"cpu": self.sample.cpu, "memory": self.sample.memory})
        } else {
            json!({"cpu": null, "memory": null})
        }
    }

    pub fn status(&self) -> Value {
        let run = self.shown().and_then(|k| self.runs.get(&k));
        let mine: Vec<Value> = self
            .incidents
            .list
            .iter()
            .filter(|i| run.is_some_and(|r| i["run"] == r.id.as_str()))
            .map(|i| {
                let mut o = i.as_object().cloned().unwrap_or_default();
                o.remove("lines");
                Value::Object(o)
            })
            .collect();
        clean(json!({
            "run": run.map(|r| r.snapshot(&self.history, now())), "unlogged": self.unlogged(),
            "processes": self.sample.tree.iter().take(6).map(|p| p.json()).collect::<Vec<_>>(), "pc": self.pc(),
            "alerts": self.alert_list(), "incidents": &mine[mine.len().saturating_sub(5)..],
            "last_incident": self.incidents.list.last().map(|i| i["id"].clone()),
            "jobs": self.jobs.view(now()),
        }))
    }

    pub fn runs_list(&self) -> Value {
        let mut all: Vec<(&String, &Run)> = self.runs.iter().collect();
        all.sort_by(|a, b| b.1.created.total_cmp(&a.1.created));
        clean(all.iter().take(15).map(|(key, r)| {
            let step = if r.state == RunState::Stopped { r.failed_step() } else { r.current_stage() };
            json!({"id": r.id, "state": r.state.name(), "kind": r.kind, "step": step, "started": stamp_iso(r.created),
                   "elapsed": text::round(r.ended.unwrap_or_else(now) - r.created), "log": key})
        }).collect::<Vec<_>>().into())
    }

    pub fn latest_error(&self) -> Value {
        match self.incidents.latest_error() {
            None => json!({"error": null}),
            Some(item) => {
                let state = self
                    .runs
                    .values()
                    .find(|r| item["run"] == r.id.as_str())
                    .map_or("old", |r| r.state.name());
                json!({"error": item, "run_state": state})
            }
        }
    }

    pub fn slow(&self) -> Value {
        let run = self.shown().and_then(|k| self.runs.get(&k));
        let report = read_text(&self.paths.data.join("slow-report.md")).unwrap_or_default();
        let mut stages: Vec<(&String, f64)> = self
            .history
            .stages
            .iter()
            .filter_map(|(k, v)| Some((k, median(v)?)))
            .collect();
        stages.sort_by(|a, b| b.1.total_cmp(&a.1));
        let usual: Map<String, Value> = stages
            .iter()
            .take(8)
            .map(|(k, v)| (k.to_string(), json!(v)))
            .collect();
        clean(
            json!({"now": self.alert_list(), "this_run": run.map(|r| r.slow_spots(&self.history)).unwrap_or_default(),
                     "biggest_steps_usual_seconds": usual, "last_report": text::cut(&report, 2500)}),
        )
    }

    fn history_list(&mut self) -> Vec<Value> {
        let mut entries: BTreeMap<String, Value> = BTreeMap::new();
        // Saved runs never change, so each file is read once.
        let paths = files(&self.paths.data.join("saved-runs"), ".json");
        self.saved.retain(|p, _| paths.contains(p));
        for path in paths {
            let at = modified(&path).unwrap_or(0.0);
            if self.saved.get(&path).is_none_or(|(t, _)| *t != at) {
                if let Some(v) =
                    read_text(&path).and_then(|t| serde_json::from_str::<Value>(&t).ok())
                {
                    let short: Map<String, Value> =
                        ["id", "state", "kind", "started", "elapsed", "step"]
                            .iter()
                            .map(|k| (k.to_string(), v[*k].clone()))
                            .collect();
                    self.saved.insert(path.clone(), (at, Value::Object(short)));
                }
            }
        }
        for (_, v) in self.saved.values() {
            entries.insert(v["id"].as_str().unwrap_or("").to_string(), v.clone());
        }
        for r in self.runs.values() {
            if !r.times.is_empty() || r.counts().0 > 0 || r.state == RunState::Running {
                let v = r.snapshot(&self.history, now());
                let short: Map<String, Value> =
                    ["id", "state", "kind", "started", "elapsed", "step"]
                        .iter()
                        .map(|k| (k.to_string(), v[*k].clone()))
                        .collect();
                entries.insert(r.id.clone(), Value::Object(short));
            }
        }
        let mut list: Vec<Value> = entries.into_values().collect();
        list.sort_by(|a, b| {
            b["started"]
                .as_f64()
                .unwrap_or(0.0)
                .total_cmp(&a["started"].as_f64().unwrap_or(0.0))
        });
        list.truncate(40);
        list
    }

    pub fn view(&mut self, run_id: &str) -> Value {
        let key = if run_id.is_empty() {
            self.shown()
        } else {
            self.runs
                .iter()
                .find(|(_, r)| r.id == run_id)
                .map(|(k, _)| k.clone())
        };
        let mut data = key
            .and_then(|k| self.runs.get(&k))
            .map(|r| r.view(&self.history, now()));
        let safe =
            !run_id.is_empty() && !run_id.contains(['/', '\\', ':']) && !run_id.contains("..");
        if data.is_none() && safe {
            data = read_text(
                &self
                    .paths
                    .data
                    .join("saved-runs")
                    .join(format!("{run_id}.json")),
            )
            .and_then(|t| serde_json::from_str(&t).ok());
        }
        let status = self.status();
        let id = data.as_ref().map(|d| d["id"].clone());
        let incidents: Vec<&Value> = self
            .incidents
            .list
            .iter()
            .filter(|i| Some(&i["run"]) == id.as_ref())
            .collect();
        let others = self.incidents.list.len() - incidents.len();
        let incidents: Vec<Value> = incidents[incidents.len().saturating_sub(8)..]
            .iter()
            .map(|v| (*v).clone())
            .collect();
        let history = self.history_list();
        let tasks = self.tasks();
        let update = self.update.clone();
        let adapters = crate::adapters::list(&self.paths.data);
        clean(
            json!({"run": data, "history": history, "incidents": incidents, "other_incidents": others,
                     "alerts": status["alerts"], "unlogged": status["unlogged"], "processes": status["processes"],
                     "pc": status["pc"], "github": self.github.shown, "sessions": self.jobs.sessions(now()), "jobs": self.jobs.view(now()),
                     "github_repo": !self.config.github_repo.is_empty(), "tasks": tasks, "update": update, "adapters": adapters}),
        )
    }

    pub fn open_file(&mut self, what: &str, run_id: &str) -> bool {
        // An id that is asked for and not here is not the one being shown: nothing is opened in its place.
        let key = self
            .runs
            .iter()
            .find(|(_, r)| r.id == run_id)
            .map(|(k, _)| k.clone())
            .or_else(|| run_id.is_empty().then(|| self.shown()).flatten());
        let saved_log = (key.is_none()
            && !run_id.is_empty()
            && run_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-._".contains(c)))
        .then(|| {
            read_text(
                &self
                    .paths
                    .data
                    .join("saved-runs")
                    .join(format!("{run_id}.json")),
            )
        })
        .flatten()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["log"].as_str().map(real_path));
        let run = key.and_then(|k| self.runs.get(&k));
        let path = if what == "slow" {
            let path = self.paths.data.join("slow-report.md");
            if let Some(r) = run {
                let _ = std::fs::write(&path, clean_names(&r.slow_report(&self.history)));
            }
            Some(path)
        } else {
            run.map(|r| r.path.clone()).or(saved_log)
        };
        match path.filter(|p| p.exists()) {
            Some(p) => Command::new("notepad.exe").arg(p).spawn().is_ok(),
            None => false,
        }
    }

    pub fn follow(&mut self, number: &str) {
        self.github.picked += 1;
        self.github.typed = (!number.is_empty()).then(|| number.to_string());
        self.github.shown = self.github.typed.as_ref().map(|n| json!({"id": n}));
    }
}

fn gh(args: &[&str]) -> Option<Value> {
    let out = Command::new("gh")
        .args(args)
        .creation_flags(NO_WINDOW | BELOW_NORMAL)
        .output()
        .ok()?;
    serde_json::from_slice(&out.stdout).ok()
}

/// Follows GitHub builds by itself: the one in progress, or the one typed into the box.
pub fn github_loop(shared: Arc<Shared>) {
    let mut next_list = 0.0;
    let mut next_view = 0.0;
    let mut running: Option<String> = None;
    let mut typed_before: (Option<String>, u64) = (None, 0);
    loop {
        std::thread::sleep(Duration::from_secs(2));
        let repo = shared.lock().config.github_repo.clone();
        if repo.is_empty() {
            continue;
        }
        let (typed, picked) = {
            let m = shared.lock();
            (m.github.typed.clone(), m.github.picked)
        };
        if (typed.clone(), picked) != typed_before {
            typed_before = (typed.clone(), picked);
            next_view = 0.0;
        }
        if typed.is_none() && now() >= next_list {
            next_list = now() + 120.0;
            let list = gh(&[
                "run",
                "list",
                "--repo",
                &repo,
                "--limit",
                "8",
                "--json",
                "databaseId,attempt,status,conclusion,displayTitle,updatedAt,url",
            ]);
            let list = list
                .as_ref()
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let id_of = |r: &Value| r["databaseId"].as_u64().map(|i| i.to_string());
            let now_running = list
                .iter()
                .find(|r| r["status"] != "completed")
                .and_then(id_of);
            // A build that was running and has ended is viewed once more, to show how it went.
            if now_running.is_some() || running.is_none() {
                running = now_running;
            }
            report_failures(&shared, &repo, &list);
        }
        let Some(number) = typed.clone().or_else(|| running.clone()) else {
            continue;
        };
        if now() < next_view {
            continue;
        }
        next_view = now() + 60.0;
        let found = gh(&[
            "run",
            "view",
            &number,
            "--repo",
            &repo,
            "--json",
            "displayTitle,status,conclusion,jobs,attempt",
        ]);
        let done = found.as_ref().is_some_and(|f| f["status"] == "completed");
        let shown = match found {
            Some(Value::Object(mut o)) => {
                o.insert("id".into(), json!(number));
                Value::Object(o)
            }
            _ => json!({"id": number, "error": "Could not read the run (is gh signed in?)."}),
        };
        {
            let mut m = shared.lock();
            // The answer was slow: if something else was picked meanwhile, it is not for the card any more.
            if m.github.typed != typed || m.github.picked != picked || m.config.github_repo != repo
            {
                continue;
            }
            m.github.shown = Some(shown);
        }
        shared.push();
        if done {
            // A run followed by hand is looked at again now and then: it may be run again, and fail this time.
            next_view = now() + 300.0;
            if typed.is_none() {
                running = None;
                next_view = 0.0;
            }
        }
    }
}

/// A GitHub build that failed in the last three hours is a problem like any other.
fn report_failures(shared: &Arc<Shared>, repo: &str, list: &[Value]) {
    for r in list.iter().filter(|r| r["conclusion"] == "failure") {
        let Some(id) = r["databaseId"].as_u64().map(|i| format!("gh-{i}")) else {
            continue;
        };
        // A run tried again is a new attempt with its own failure.
        let attempt = r["attempt"].as_u64().unwrap_or(1).max(1);
        let id = if attempt > 1 {
            format!("{id}-{attempt}")
        } else {
            id
        };
        let recent = r["updatedAt"].as_str().is_some_and(|t| {
            // GitHub gives UTC; compare against the UTC clock.
            let cutoff = now() - 3.0 * 3600.0;
            utc_text(cutoff).as_str() < t
        });
        let known = {
            let m = shared.lock();
            m.github.reported.contains(&id)
                || m.incidents.list.iter().any(|i| i["run"] == id.as_str())
        };
        if !recent || known {
            continue;
        }
        let number = r["databaseId"]
            .as_u64()
            .map_or(String::new(), |i| i.to_string());
        let attempt_text = attempt.to_string();
        let jobs = gh(&[
            "run",
            "view",
            &number,
            "--repo",
            repo,
            "--attempt",
            &attempt_text,
            "--json",
            "jobs",
        ])
        .unwrap_or_default();
        let step = jobs["jobs"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|j| j["steps"].as_array().into_iter().flatten())
            .find(|s| s["conclusion"] == "failure")
            .and_then(|s| s["name"].as_str())
            .unwrap_or("the build")
            .to_string();
        let title = r["displayTitle"].as_str().unwrap_or("");
        let p = Problem {
            category: "stopped".into(),
            severity: "error".into(),
            reason: format!("GitHub build failed: {title}"),
            next: "Ask Claude to read the failed step's log.".into(),
            step,
            lines: vec![format!("gh run view {number} --repo {repo} --log-failed")],
            resolve: None,
        };
        let mut m = shared.lock();
        m.github.reported.push(id.clone());
        let url = r["url"].as_str().unwrap_or("").to_string();
        m.add_incident(&id, &url, &p, false);
    }
}

fn utc_text(epoch: f64) -> String {
    let days = (epoch / 86_400.0).floor() as i64;
    let secs = (epoch - days as f64 * 86_400.0) as i64;
    // Civil date from days since 1970 (Howard Hinnant's method).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(mo <= 2);
    format!(
        "{y:04}-{mo:02}-{d:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

/// The loop: find logs, read what is new, look at the processes.
pub fn run_loop(shared: Arc<Shared>) {
    let mut watcher = Watcher::new();
    let (mut next_discover, mut next_sample, mut next_push) = (0.0, 0.0, 0.0);
    loop {
        let at = now();
        // One bad file must never stop the monitor.
        let step = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut changed = {
                let mut m = shared.lock();
                if at >= next_discover {
                    m.discover();
                    next_discover = at + 5.0;
                }
                m.read_logs()
            };
            if at >= next_sample {
                let mut sample = watcher.sample();
                let mut m = shared.lock();
                if m.demo {
                    sample.tree.clear();
                    sample.tree_cores = 0.0;
                    sample.tree_io_kb = 0;
                }
                let quick = !sample.tree.is_empty() || m.active().is_some();
                m.check(sample);
                next_sample = at + if quick { 3.0 } else { 10.0 };
                changed = true;
            }
            let fresh = shared.lock().open_windows();
            for (key, place, title) in fresh {
                spawn_window(&key, place, &title);
            }
            changed
        }));
        let changed = step.unwrap_or_else(|_| {
            std::thread::sleep(Duration::from_secs(3));
            false
        });
        let busy = {
            let m = shared.lock();
            m.active().is_some() || !m.sample.tree.is_empty()
        };
        if changed || (busy && at >= next_push) {
            next_push = at + 1.0;
            shared.push();
        }
        std::thread::sleep(Duration::from_millis(if busy { 500 } else { 2000 }));
    }
}

/// A task's window, in a process of its own.  Asking again for one that is up only raises it.
fn spawn_window(key: &str, place: usize, title: &str) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe)
            .args(["--window", "--task", key, "--place", &place.to_string()])
            .args(["--name", title])
            .spawn();
    }
}

/// The window's title.  A mark made from the whole key: two tasks must never share a title, or one window would give way.
fn window_title(key: &str, label: &str) -> String {
    let label = clean_names(label);
    if label.starts_with("Spine") {
        format!("{label} {}", window_mark(key))
    } else {
        format!("Spine \u{b7} {label} {}", window_mark(key))
    }
}

/// How every task window's title ends.
fn window_mark(key: &str) -> String {
    let mark = key.bytes().fold(0x811C_9DC5_u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    format!("\u{b7} {mark:08x}")
}

/// The last few lines a file holds, without Spine's own `[check]` notes and without blanks.
fn tail_lines(path: &Path, n: usize) -> Vec<String> {
    let mut bytes = vec![];
    let Ok(mut file) = std::fs::File::open(path) else {
        return vec![];
    };
    let size = file.metadata().map_or(0, |m| m.len());
    if std::io::Seek::seek(
        &mut file,
        std::io::SeekFrom::Start(size.saturating_sub(4000)),
    )
    .is_err()
        || file.read_to_end(&mut bytes).is_err()
    {
        return vec![];
    }
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<String> = text
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty() && !l.starts_with("[check]"))
        .map(str::to_string)
        .collect();
    lines[lines.len().saturating_sub(n)..].to_vec()
}

/// A path as a saved run keeps it, with the profile folder written as `%USERPROFILE%`, back to where the file is.
fn real_path(kept: &str) -> PathBuf {
    match (
        kept.strip_prefix("%USERPROFILE%"),
        std::env::var("USERPROFILE"),
    ) {
        (Some(rest), Ok(profile)) => PathBuf::from(format!("{profile}{rest}")),
        _ => PathBuf::from(kept),
    }
}

/// What a warning is filed under: the run, then the kind.  The bar keeps "0131-120000-app" apart from "0131-120000-app2".
fn alert_key(run: &str, kind: &str) -> String {
    format!("{run}|{kind}")
}

/// The number a run started by `check.py` carries: the 16 hex digits ending its log's name.
pub fn hex_of(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let last = stem.rsplit('-').next()?;
    control::valid_id(last).then(|| last.to_string())
}

/// A process can have written a log only if it was already running when the log was made.
fn could_have_written(process_started: f64, log_created: f64) -> bool {
    process_started <= log_created + 2.0
}

#[cfg(test)]
mod pile_up_tests {
    use super::*;

    fn runs_folder(data: &Path, count: usize, tag: &str) {
        let runs = data.join("runs");
        assert!(std::fs::create_dir_all(&runs).is_ok());
        for n in 0..count {
            let name = format!("check-20261222-{tag}{n:04}-{n:016x}");
            for ending in [".log", ".err", ".done"] {
                assert!(std::fs::write(runs.join(format!("{name}{ending}")), "x\n").is_ok());
            }
        }
    }

    /// W9: hundreds of runs in a row used to leave thousands of files until the hourly tidy.
    #[test]
    fn many_small_runs_are_tidied_without_waiting_an_hour() {
        let data = std::env::temp_dir().join(format!("spine-pile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        assert!(std::fs::create_dir_all(&data).is_ok());
        let mut m = Monitor::new(Paths { data: data.clone() }, false, false);
        m.discover(); // the first look tidies
        runs_folder(&data, 150, "1");
        m.tidied = now() - 60.0; // tidied a minute ago: the old rule would wait nearly an hour
        m.discover();
        let left = files(&data.join("runs"), ".log").len();
        assert!(left <= 40, "{left} logs left");
        // Only its own: the PC running this test may be writing build logs that Spine follows too.
        let own = data.to_string_lossy().replace('/', "\\");
        let kept = m.runs.keys().filter(|k| k.starts_with(&own)).count();
        assert_eq!(kept, left, "runs remembered");
        let _ = std::fs::remove_dir_all(&data);
    }
}

#[cfg(test)]
mod stop_and_saved_tests {
    use super::*;

    fn fresh(name: &str) -> (PathBuf, Monitor) {
        let data = std::env::temp_dir().join(format!("spine-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        assert!(std::fs::create_dir_all(data.join("runs")).is_ok());
        let m = Monitor::new(Paths { data: data.clone() }, false, false);
        (data, m)
    }

    const HEX: &str = "00000000000000aa";

    /// A run whose wrapper has just written its last words, as check.py leaves it.
    fn ended_run(m: &mut Monitor, data: &Path, text: &str) -> String {
        let log = data
            .join("runs")
            .join(format!("check-20261231-120000-{HEX}.log"));
        let start = format!("[check] run: demo\n[check] receipt\n{text}");
        assert!(std::fs::write(&log, &start).is_ok());
        assert!(std::fs::write(log.with_extension("err"), "").is_ok());
        let done = json!({"exit": 130, "out": start.len(), "err": 0, "ms": 5, "doubt": ""});
        assert!(std::fs::write(log.with_extension("done"), done.to_string()).is_ok());
        append(&log, "\n[check] exit 130\n");
        let key = log.to_string_lossy().to_string();
        m.runs.insert(key.clone(), Run::new(&log, Some(now())));
        key
    }

    fn started(stop_at: f64, cancelled: bool) -> control::Started {
        control::Started {
            id: HEX.into(),
            at: now(),
            stop_at,
            cancelled,
            ..Default::default()
        }
    }

    #[test]
    fn a_run_stopped_on_request_is_not_reported_as_a_failure() {
        let look = |entry: Option<control::Started>| {
            let (data, mut m) = fresh("asked");
            m.control.table.extend(entry);
            let words = "Traceback (most recent call last):\nKeyboardInterrupt\n";
            let key = ended_run(&mut m, &data, words);
            m.read_logs();
            let state = m.runs.get(&key).map(|r| r.state);
            let said = m.run_brief(HEX)["state"].clone();
            let told = m.incidents.list.iter().any(|i| i["severity"] == "error");
            let filed = files(&data.join("errors"), ".txt").len();
            let _ = std::fs::remove_dir_all(&data);
            (state, said, told, filed)
        };
        // The stop is still going on (not yet "cancelled") while the wrapper writes its end.
        let (state, said, told, filed) = look(Some(started(now() - 1.0, false)));
        assert_eq!(state, Some(RunState::Ended));
        assert_eq!(said, "cancelled");
        assert!(!told, "a problem was reported");
        assert_eq!(filed, 0, "an error summary was saved");
        // After a restart of Spine the finished stop is all that is known.
        assert!(!look(Some(started(0.0, true))).2);
        // Nobody asked, or the command had failed before anybody did: a failure like any other.
        for entry in [
            None,
            Some(started(now() + 60.0, false)),
            Some(started(now() + 60.0, true)),
            Some(started(now() - 3600.0, false)),
        ] {
            let (state, said, told, _) = look(entry);
            assert_eq!(state, Some(RunState::Stopped));
            assert_eq!(said, "failed");
            assert!(told);
        }
    }

    /// "Open log" on an earlier run said "That log is gone" for every log under the profile folder.
    #[test]
    fn the_log_a_saved_run_names_can_be_found_again() {
        let profile = std::env::var("USERPROFILE").unwrap_or_default();
        let log = format!("{profile}\\project\\build.log");
        assert_eq!(real_path(&clean_names(&log)), PathBuf::from(&log));
        assert_eq!(real_path("D:\\x.log"), PathBuf::from("D:\\x.log"));
    }

    /// The command prints an error on its way out, and Spine reads it before the wrapper has written the end.
    #[test]
    fn an_error_printed_during_a_stop_waits_for_how_the_stop_ends() {
        for works in [true, false] {
            let (data, mut m) = fresh("during");
            m.control.table.push(started(now(), false));
            let log = data
                .join("runs")
                .join(format!("check-20261231-120000-{HEX}.log"));
            let words = "[check] run: demo\n[check] receipt\nerror: the work was cut off\n";
            assert!(std::fs::write(&log, words).is_ok());
            assert!(std::fs::write(log.with_extension("err"), "").is_ok());
            let key = log.to_string_lossy().to_string();
            m.runs.insert(key.clone(), Run::new(&log, Some(now())));
            m.read_logs();
            m.read_logs();
            assert_eq!(m.runs.get(&key).map(|r| r.state), Some(RunState::Running));
            assert!(m.incidents.list.is_empty(), "told too early");
            m.control.finish_stop(HEX, works);
            m.settle_cancelled();
            m.read_logs();
            assert_eq!(m.incidents.list.is_empty(), works);
            let _ = std::fs::remove_dir_all(&data);
        }
    }

    #[test]
    fn a_warning_of_one_run_is_not_another_runs() {
        let (data, mut m) = fresh("alerts");
        m.alert("0131-120000-app2", "hung", "x", "y", "z");
        let own = alert_key("0131-120000-app", "");
        assert!(!m.alerts.iter().any(|(k, _)| k.starts_with(&own)));
        let _ = std::fs::remove_dir_all(&data);
    }

    /// What outlives a log: the saved run, its summary, the slow report and the incident list.  The value is made
    /// while the test runs, so none is written down anywhere.
    #[test]
    fn nothing_spine_saves_keeps_a_password_a_build_printed() {
        let (data, mut m) = fresh("kept");
        let word = format!("made{}up", std::process::id());
        let line = format!("error: cannot reach postgres://me:{word}@db/x\n");
        ended_run(&mut m, &data, &line);
        m.read_logs();
        let mut seen = 0;
        let mut look = vec![data.clone()];
        while let Some(folder) = look.pop() {
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if !path.ends_with("runs") {
                        look.push(path);
                    }
                    continue;
                }
                seen += 1;
                let bytes = std::fs::read(&path).unwrap_or_default();
                let text = String::from_utf8_lossy(&bytes);
                assert!(!text.contains(&word), "{} keeps it: {text}", path.display());
            }
        }
        assert!(seen >= 4, "only {seen} files were saved");
        let _ = std::fs::remove_dir_all(&data);
    }
}

#[cfg(test)]
mod other_builds_tests {
    use super::*;

    /// A finished log without an end marker must not stay "running" because another build was opened after it.
    #[test]
    fn a_build_that_started_after_a_log_does_not_keep_it_running() {
        let data = std::env::temp_dir().join(format!("spine-others-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        assert!(std::fs::create_dir_all(&data).is_ok());
        let log = data.join("build.log");
        assert!(std::fs::write(&log, "compiling\nlinking\n").is_ok());
        let tool = |age: i64| Sample {
            tree: vec![crate::procs::Proc {
                pid: 1,
                name: "cargo.exe".into(),
                age,
                ..Default::default()
            }],
            ..Default::default()
        };
        let state_after = |tool_age: i64| {
            let mut m = Monitor::new(Paths { data: data.clone() }, false, false);
            let key = log.to_string_lossy().to_string();
            m.runs
                .insert(key.clone(), Run::new(&log, Some(now() - 3600.0)));
            m.read_logs();
            if let Some(run) = m.runs.get_mut(&key) {
                run.pretend_quiet(300.0);
            }
            m.check(tool(tool_age));
            m.runs.get(&key).map(|r| r.state)
        };
        // The log was last written five minutes ago.  Another build opened a minute and a half ago, long after it
        // went quiet: this one is over.
        assert_ne!(
            state_after(90),
            Some(RunState::Running),
            "a later build kept it running"
        );
        // The next step of a chained build began a minute after the last line: it may be writing still.
        assert_eq!(
            state_after(240),
            Some(RunState::Running),
            "a chained build's next step was ignored"
        );
        // A build that was already going when the log was made may still be writing to it.
        assert_eq!(state_after(7200), Some(RunState::Running));
        let _ = std::fs::remove_dir_all(&data);
    }
}

#[cfg(test)]
mod reuse_tests {
    use super::could_have_written;

    #[test]
    fn a_process_started_after_the_log_is_a_reused_number() {
        assert!(could_have_written(99.0, 100.0));
        assert!(!could_have_written(160.0, 100.0));
    }
}

#[cfg(test)]
mod reopen_tests {
    use super::*;

    /// A long benchmark that pauses is "Ended", then writes again: it must be followed again.
    #[test]
    fn a_log_marked_ended_is_followed_again_when_it_grows() {
        let data = std::env::temp_dir().join(format!("spine-reopen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        assert!(std::fs::create_dir_all(&data).is_ok());
        let log = data.join("bench.log");
        assert!(std::fs::write(&log, "round 1\n").is_ok());
        let mut m = Monitor::new(Paths { data: data.clone() }, false, false);
        let key = log.to_string_lossy().to_string();
        m.runs
            .insert(key.clone(), Run::new(&log, Some(now() - 3600.0)));
        let go_quiet = |m: &mut Monitor, seconds: f64| {
            if let Some(run) = m.runs.get_mut(&key) {
                run.pretend_quiet(seconds);
            }
            m.check(Sample::default());
        };
        let state = |m: &Monitor| m.runs.get(&key).map(|r| (r.state, r.ended.is_some()));
        let write = |text: &str| {
            let added = std::fs::OpenOptions::new()
                .append(true)
                .open(&log)
                .and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()));
            assert!(added.is_ok());
        };

        m.read_logs();
        go_quiet(&mut m, 300.0);
        assert_eq!(state(&m), Some((RunState::Ended, true)));
        assert!(m.incidents.latest_error().is_some());

        write("round 2\n");
        m.read_logs();
        assert_eq!(state(&m), Some((RunState::Running, false)));
        assert!(
            m.incidents.latest_error().is_none(),
            "the report is taken back"
        );

        go_quiet(&mut m, 300.0);
        assert_eq!(
            state(&m),
            Some((RunState::Running, false)),
            "a pause no longer ends it"
        );
        go_quiet(&mut m, 2000.0);
        assert_eq!(state(&m), Some((RunState::Ended, true)));
        assert!(
            m.incidents.latest_error().is_some(),
            "dying after waking is still reported"
        );

        // A log cleared and started over is a new run: it does not inherit the old one's end.
        assert!(std::fs::write(&log, "x\n").is_ok());
        m.read_logs();
        assert_eq!(state(&m), Some((RunState::Running, false)));
        m.runs
            .insert(key.clone(), Run::new(&log, Some(now() - 3600.0)));
        m.read_logs();
        go_quiet(&mut m, 300.0);

        // Ending for real among the new lines counts, and stays.
        write("Done: all rounds\n");
        m.read_logs();
        assert_eq!(state(&m), Some((RunState::Passed, true)));
        write("trailing line\n");
        m.read_logs();
        assert_eq!(state(&m), Some((RunState::Passed, true)));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_most_specific_profile_wins_in_either_order() {
        let make = |name: &str, folder: &str| Profile {
            name: name.into(),
            folder: folder.into(),
            ..Default::default()
        };
        let log = "c:\\work\\app-b\\build.log";
        for list in [
            vec![make("a", "app"), make("b", "app-b")],
            vec![make("b", "app-b"), make("a", "app")],
        ] {
            assert_eq!(pick_profile(&list, log).map(|p| p.name.as_str()), Some("b"));
        }
        assert_eq!(
            pick_profile(&[make("a", "app"), make("c", "app")], log).map(|p| p.name.as_str()),
            Some("a")
        );
        assert!(pick_profile(&[make("x", "")], log).is_none());
    }

    #[test]
    fn a_powershell_log_is_found_by_its_words() {
        let wide: Vec<u8> = "\u{feff}test session starts\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let plain = marker_text(&wide);
        assert!(
            MARKERS
                .iter()
                .any(|m| plain.windows(m.len()).any(|w| w == m.as_bytes())),
            "{}",
            String::from_utf8_lossy(&plain)
        );
    }
}
