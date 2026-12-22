// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! A very light look at what builds and tests are running.
use monitor_core::text::{now, round};
use monitor_core::{re, win};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

struct Entry {
    created: f64,
    cmd: String,
    name: String,
    parent: u32,
    rss: u64,
    cpu: Option<f64>,
    io: Option<u64>,
    dcpu: f64,
    dio: u64,
}

#[derive(Clone, Default)]
pub struct Proc {
    pub pid: u32,
    pub name: String,
    pub what: String,
    pub age: i64,
    pub mb: i64,
    pub cpu: i64,
    pub io_kb: i64,
}

impl Proc {
    pub fn json(&self) -> Value {
        json!({"pid": self.pid, "name": self.name, "what": self.what, "age": self.age, "mb": self.mb,
               "cpu": self.cpu, "io_kb": self.io_kb})
    }
}

#[derive(Clone, Default)]
pub struct Sample {
    pub sampled: bool,
    pub cpu: i64,
    pub memory: u32,
    pub tree: Vec<Proc>,
    pub tree_cpu: i64,
    pub tree_cores: f64,
    pub tree_io_kb: i64,
    pub tree_mb: i64,
    pub other: String,
    pub other_cpu: i64,
}

fn label(cmd: &str) -> Option<String> {
    let table: &[(&regex::Regex, &str)] = &[
        (re!(r"(?i)exec\(eval\(sys\.stdin"), "test worker"),
        (
            re!(r"(?i)rustc.*--crate-name (\S+)"),
            "compiling Rust crate {0}",
        ),
        (re!(r"(?i)-m pytest"), "tests (pytest)"),
        (
            re!(r"(?i)-m PyInstaller|PyInstaller[\\/]isolated"),
            "PyInstaller",
        ),
        (re!(r"(?i)ISCC"), "Inno Setup: making the installer"),
        (
            re!(r"(?i)-m pip install|pip\.exe.*install"),
            "installing packages",
        ),
        (
            re!(r#"(?i)\bcargo(?:\.exe)?"? (build|test|clippy|fmt|check)"#),
            "cargo {0}",
        ),
        (
            re!(r"(?i)\b(?:npm|pnpm|yarn)(?:-cli\.js)?\b.*\b(install|ci|test|build)\b"),
            "npm {0}",
        ),
        (
            re!(r"(?i)\b(vitest|jest|webpack|vite|tsc|gradle|msbuild|cmake|ninja)\b"),
            "{0}",
        ),
        (
            re!(r"(?i)\bdotnet(?:\.exe)?\S* (build|test|publish)"),
            "dotnet {0}",
        ),
        (re!(r"(?i)\bgo(?:\.exe)?\S* (build|test)"), "go {0}"),
        (re!(r"(?i)ffmpeg"), "FFmpeg"),
        (re!(r"(?i)build\w*\.ps1"), "build script"),
        (re!(r#"(?i)check\.py"? run "#), "watched command"),
    ];
    table.iter().find_map(|(pattern, text)| {
        let m = pattern.captures(cmd)?;
        Some(text.replace("{0}", m.get(1).map_or("", |g| g.as_str())))
    })
}

pub struct Watcher {
    info: HashMap<u32, Entry>,
    system: (f64, f64),
    cores: f64,
    last: f64,
}

impl Watcher {
    pub fn new() -> Self {
        Watcher {
            info: HashMap::new(),
            system: win::system_times(),
            cores: std::thread::available_parallelism().map_or(1, |n| n.get()) as f64,
            last: now(),
        }
    }

    pub fn sample(&mut self) -> Sample {
        let at = now();
        let gap = (at - self.last).max(0.5);
        self.last = at;
        let (busy, total) = win::system_times();
        let cpu_pc = 100.0 * (busy - self.system.0) / (total - self.system.1).max(0.01);
        self.system = (busy, total);
        let procs = win::processes();
        let mut alive = HashSet::new();
        for (pid, parent, name) in procs {
            alive.insert(pid);
            let Some(handle) = win::Process::query(pid) else {
                continue;
            };
            let u = handle.usage();
            let fresh = self
                .info
                .get(&pid)
                .is_none_or(|e| (e.created - u.created).abs() > 0.001);
            if fresh {
                let cmd = handle.command_line();
                self.info.insert(
                    pid,
                    Entry {
                        created: u.created,
                        cmd,
                        name: String::new(),
                        parent: 0,
                        rss: 0,
                        cpu: None,
                        io: None,
                        dcpu: 0.0,
                        dio: 0,
                    },
                );
            }
            if let Some(e) = self.info.get_mut(&pid) {
                e.dcpu = e.cpu.map_or(0.0, |c| (u.cpu - c).max(0.0));
                e.dio = e.io.map_or(0, |i| u.io.saturating_sub(i));
                e.cpu = Some(u.cpu);
                e.io = Some(u.io);
                e.parent = parent;
                e.name = name;
                e.rss = u.rss;
            }
        }
        self.info.retain(|pid, _| alive.contains(pid));

        // What marks a process as the top of a build or test run.
        let root = re!(
            r#"(?i)build\w*\.ps1|-m pytest|-m PyInstaller|check\.py"? run |\bcargo(?:\.exe)?"? (?:build|test|clippy)|\bgo(?:\.exe)?"? (?:build|test)\b|\b(?:npm|pnpm|yarn)(?:-cli\.js)?"? (?:test|run build|run test)|\bdotnet(?:\.exe)?"? (?:build|test|publish)"#
        );
        let root_names =
            re!(r"(?i)^(powershell|pwsh|python|pythonw|cargo|py|node|dotnet|go)\.exe$");
        let me = std::process::id();
        let mut mine: HashSet<u32> = self
            .info
            .iter()
            .filter(|(&pid, e)| pid != me && root_names.is_match(&e.name) && root.is_match(&e.cmd))
            .map(|(&pid, _)| pid)
            .collect();
        loop {
            let more: Vec<u32> = self
                .info
                .iter()
                .filter(|(pid, e)| {
                    !mine.contains(pid)
                        && mine.contains(&e.parent)
                        && self
                            .info
                            .get(&e.parent)
                            .is_some_and(|p| p.created <= e.created + 1.0)
                })
                .map(|(&pid, _)| pid)
                .collect();
            if more.is_empty() {
                break;
            }
            mine.extend(more);
        }
        let mut s = Sample {
            sampled: true,
            cpu: round(cpu_pc),
            memory: win::memory().0,
            ..Default::default()
        };
        let mut pids: Vec<&u32> = mine.iter().collect();
        pids.sort();
        for pid in pids {
            let Some(e) = self.info.get(pid) else {
                continue;
            };
            if e.name.eq_ignore_ascii_case("conhost.exe") {
                continue;
            }
            s.tree.push(Proc {
                pid: *pid,
                name: e.name.clone(),
                what: label(&e.cmd).unwrap_or_else(|| e.name.clone()),
                age: round(at - e.created),
                mb: round(e.rss as f64 / 1_048_576.0),
                cpu: round(100.0 * e.dcpu / gap),
                io_kb: round(e.dio as f64 / 1024.0 / gap),
            });
        }
        s.tree.sort_by_key(|p| (-p.cpu, -p.mb));
        let sum: i64 = s.tree.iter().map(|p| p.cpu).sum();
        s.tree_cpu = round(sum as f64 / self.cores);
        s.tree_cores = sum as f64 / 100.0;
        s.tree_io_kb = s.tree.iter().map(|p| p.io_kb).sum();
        s.tree_mb = s.tree.iter().map(|p| p.mb).sum();
        let mut others: HashMap<&str, f64> = HashMap::new();
        for (&pid, e) in &self.info {
            if !mine.contains(&pid) && pid != 0 && pid != me {
                *others.entry(e.name.as_str()).or_default() += e.dcpu;
            }
        }
        if let Some((name, used)) = others.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)) {
            s.other = name.to_string();
            s.other_cpu = round(100.0 * used / gap / self.cores);
        }
        s
    }
}
