// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.

//! `spine --mcp`: the connector AI tools talk to, over stdio.  It asks the running monitor on this PC.  The twelve
//! reading tools run nothing and write only Spine's own watch list and fix notes.  The control tools (`service`,
//! `run_start`, `run_stop`, `run_wait`, `tasks`, `label`, `window`) start and end Spine itself and runs inside
//! folders a person has allowed, and nothing else; they delete nothing.  The client may be someone else's service, so
//! every answer has paths, file and test names, tokens, addresses, the user name and the user's hidden words taken out.

// `re!` compiles each pattern once however often it is reached, so a loop costs nothing.
#![allow(clippy::regex_creation_in_loops)]

use monitor_core::history::{read_text, set_aside};
use monitor_core::re;
use monitor_core::text::{cut, now};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::io::{BufRead, Read, Write};
use std::net::TcpStream;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

#[path = "mcp_control.rs"]
mod drive;

const NO_WINDOW: u32 = 0x0800_0000;

struct Mcp {
    data: PathBuf,
}

// ---- hiding what must not leave -----------------------------------------------------------------------------------

fn hide_words(data: &Path) -> Vec<String> {
    read_text(&data.join("config.json"))
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["hide_words"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|w| w.as_str())
        .filter(|w| w.chars().count() > 2)
        .map(str::to_string)
        .collect()
}

fn scrub(text: &str, hidden: &[String]) -> String {
    let mut out = monitor_core::text::hide_secrets(text);
    out = re!(r"(?i)\b(?:https?|wss?|ftp|file)://\S+")
        .replace_all(&out, "<url>")
        .into_owned();
    out = re!(r"[\w.+-]+@[\w-]+\.[\w.]+")
        .replace_all(&out, "<email>")
        .into_owned();
    // Windows, UNC and unix paths, also with doubled backslashes; spaces inside folder names are swallowed too.
    out = re!(r#"(?:%\w+%|\b[A-Za-z]:|\\\\)[\\/]+[^"'<>|\r\n]*"#)
        .replace_all(&out, "<path>")
        .into_owned();
    out = re!(r"(^|[^\w.])/(?:home|Users)/\S+")
        .replace_all(&out, "${1}<path>")
        .into_owned();
    out = re!(r"(?:[\w.-]+[\\/]+)+[\w.-]+")
        .replace_all(&out, "<path>")
        .into_owned();
    out = re!(r"(?i)\b[\w.-]+\.(?:py|rs|ps1|pyd|dll|exe|toml|json|iss|spec|md|log|txt|zip|ico|js|ts|tsx|cs|cpp|go|java)\b(?::\d+)*")
        .replace_all(&out, "<file>")
        .into_owned();
    out = re!(r"\btest_\w+(?:\[[^\]]*\])?|\btests\.\w+")
        .replace_all(&out, "<test>")
        .into_owned();
    for word in hidden {
        if let Ok(pattern) = regex::Regex::new(&format!(r"(?i)\b\w*{}\w*", regex::escape(word))) {
            out = pattern.replace_all(&out, "<name>").into_owned();
        }
    }
    monitor_core::text::clean_names(&out)
}

/// Adds a line to a list that may have been made by hand: on a line of its own, and in the encoding the file has
/// (Windows PowerShell's `>` writes UTF-16; UTF-8 added to that would spoil both).
fn add_line(list: &Path, line: &str) -> bool {
    let bytes = std::fs::read(list).unwrap_or_default();
    let wide: Option<fn(u16) -> [u8; 2]> = match bytes.get(..2) {
        Some([0xFF, 0xFE]) => Some(u16::to_le_bytes),
        Some([0xFE, 0xFF]) => Some(u16::to_be_bytes),
        _ => None,
    };
    let encode = |text: &str| match wide {
        Some(pair) => text.encode_utf16().flat_map(pair).collect(),
        None => text.as_bytes().to_vec(),
    };
    let mark = if wide.is_some() { 2 } else { 0 };
    let open_line = bytes.len() > mark && !bytes.ends_with(&encode("\n"));
    let lead = if open_line { "\n" } else { "" };
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(list)
        .and_then(|mut f| f.write_all(&encode(&format!("{lead}{line}\n"))))
        .is_ok()
}

/// What goes with the command only the user may run.
fn allow_hint(command: &str) -> String {
    format!("Only the user can allow this, once. Give them this exact command to run in PowerShell, and do not run it yourself: {command}")
}

/// A driving tool's answer, scrubbed like every other, except the one line that has to work when pasted: the
/// `spine --allow ...` command, and the hint that repeats it.  That command names only the folder the caller itself
/// asked to run in (and the project it belongs to), with the user's profile written as `$env:USERPROFILE`, so it
/// tells the caller little new; with its folder scrubbed away it could not be run at all.  It is put back only when
/// it is that command and nothing else.  The command names the real folder (a worktree's project, a link's target),
/// which can hold a word the user asked to keep hidden: then nothing is put back, and the hint says what to do.
fn scrub_answer(said: Value, hidden: &[String]) -> Value {
    let command = said["command_for_the_user"]
        .as_str()
        .filter(|c| c.starts_with("spine --allow ") && !c.contains(['\n', '\r']))
        .map(str::to_string);
    let mut out = scrub_all(said, hidden);
    if let Some(command) = command {
        let lower = command.to_lowercase();
        if hidden.iter().any(|w| lower.contains(&w.to_lowercase())) {
            out["hint"] = json!("Only the user can allow this, once. The folder's name holds a word they keep hidden, so the command cannot be written out here: they run `spine --allow` with that folder themselves, in PowerShell. Do not run it yourself.");
        } else {
            out["hint"] = json!(allow_hint(&command));
            out["command_for_the_user"] = json!(command);
        }
    }
    out
}

/// Every string about to be returned, keys too.
fn scrub_all(value: Value, hidden: &[String]) -> Value {
    match value {
        Value::String(s) => Value::String(scrub(&s, hidden)),
        Value::Array(a) => Value::Array(a.into_iter().map(|v| scrub_all(v, hidden)).collect()),
        Value::Object(o) => Value::Object(
            o.into_iter()
                .map(|(k, v)| (scrub(&k, hidden), scrub_all(v, hidden)))
                .collect(),
        ),
        other => other,
    }
}

fn texts(list: &Value) -> Vec<&str> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

/// The lines around an error without the source code that tracebacks and compilers quote, repeats removed (even when
/// only numbers differ) and the size capped.
fn digest(lines: &[&str]) -> Vec<String> {
    let (mut out, mut seen, mut size) = (vec![], HashSet::new(), 0);
    for line in lines {
        if re!(r"^(\s{4,}|>\s|\s*\d*\s*\|)").is_match(line) {
            continue;
        }
        let line = if re!(r"^E\s+assert\b").is_match(line) {
            "E assert failed"
        } else {
            line.split(": [{").next().unwrap_or(line)
        };
        let key = re!(r"\d+|0x[0-9a-fA-F]+")
            .replace_all(line.trim(), "#")
            .into_owned();
        if key.is_empty() || !seen.insert(key) {
            continue;
        }
        let line = cut(line, 200);
        size += line.len();
        if size > 900 || out.len() >= 15 {
            break;
        }
        out.push(line.to_string());
    }
    out
}

/// The same failure on another day or folder gives the same text: paths and numbers are dropped.  check.py does the
/// same, so both share the fix notes.
fn signature(reason: &str) -> String {
    let lower = reason.to_lowercase();
    let text = re!(r"(?:[a-z]:)?(?:[\w.-]*[\\/])+").replace_all(&lower, "");
    let text = re!(r"0x[0-9a-f]+|\d+").replace_all(&text, "#");
    cut(re!(r"\s+").replace_all(&text, " ").trim(), 200).to_string()
}

/// The tests counted so far in a run, as passed and failed (a failed one is counted in `ran` too).
pub(crate) fn test_counts(run: &Value) -> Option<Value> {
    let ran = run["tests"]["done"].as_u64().unwrap_or(0);
    let failed = run["tests"]["failed"].as_u64().unwrap_or(0);
    (ran > 0 || failed > 0).then(|| {
        let ran = ran.max(failed);
        json!({"passed": ran - failed, "failed": failed, "ran": ran})
    })
}

/// Failure text too bare to say what went wrong ("error", "build failed", "exit code #"): a fix noted for it would be
/// offered for every unrelated failure that reads the same, so none is kept or shown.  It takes at least two words
/// that are not just failure words.
fn generic(sig: &str) -> bool {
    // Spine's own words for "it failed and I cannot say why" are the most generic of all, however many words they have.
    if sig.starts_with("a step stopped with an error")
        || sig.starts_with("the run stopped without saying")
    {
        return true;
    }
    const BARE: [&str; 24] = [
        "error",
        "errors",
        "failed",
        "failure",
        "fail",
        "exit",
        "code",
        "status",
        "build",
        "test",
        "tests",
        "command",
        "process",
        "returned",
        "non",
        "zero",
        "did",
        "not",
        "successfully",
        "with",
        "the",
        "was",
        "has",
        "had",
    ];
    sig.split(|c: char| !c.is_alphabetic())
        .filter(|w| w.len() > 2 && !BARE.contains(w))
        .count()
        < 2
}

/// A rule's pattern as check.py reads it: `*`, `?`, `[abc]` and `[!abc]`.
fn glob(pattern: &str) -> Option<regex::Regex> {
    let body = regex::escape(pattern)
        .replace(r"\*", ".*")
        .replace(r"\?", ".");
    let body = re!(r"\\\[(!?)(.+?)\\\]").replace_all(&body, |c: &regex::Captures| {
        let not = if c[1].is_empty() { "" } else { "^" };
        format!("[{not}{}]", c[2].replace(r"\-", "-"))
    });
    regex::Regex::new(&format!("(?i)^{body}$")).ok()
}

/// More test files than this for one changed file cannot go on one command line; check.py has the same limit.
const MANY: usize = 100;

/// Files under `folder` with this name, not too deep and not in the usual heaps.
fn find(folder: &Path, name: &str, depth: usize, found: &mut Vec<PathBuf>) {
    if depth > 5 || found.len() > MANY {
        return;
    }
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let own = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if !own.starts_with('.')
                && !["node_modules", "target", "dist", "build", "venv"].contains(&own.as_str())
            {
                find(&path, name, depth + 1, found);
            }
        } else if own.eq_ignore_ascii_case(name) {
            found.push(path);
        }
    }
}

fn changed_files(folder: &Path) -> Result<Vec<String>, String> {
    let git = |args: &[&str]| -> Result<Vec<String>, String> {
        let done = Command::new("git")
            .arg("-C")
            .arg(folder)
            .args(args)
            .creation_flags(NO_WINDOW)
            .output()
            .map_err(|_| "affected_plan needs git.".to_string())?;
        if !done.status.success() {
            return Err("affected_plan needs a git repository.".into());
        }
        Ok(String::from_utf8_lossy(&done.stdout)
            .split('\0')
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .collect())
    };
    // -z: without it git writes a name with an accent in quotes and codes, which no rule matches.
    let mut all = git(&["diff", "--name-only", "--relative", "-z", "HEAD"])?;
    all.extend(git(&["ls-files", "--others", "--exclude-standard", "-z"])?);
    all.sort();
    all.dedup();
    Ok(all)
}

/// Which commands cover what changed: rules from .spine.json, else pytest files named after the changed ones.
fn plan(folder: &Path) -> Result<Value, String> {
    let config: Value = match read_text(&folder.join(".spine.json")) {
        Some(t) => {
            serde_json::from_str(&t).map_err(|_| ".spine.json is not valid JSON.".to_string())?
        }
        None => json!({}),
    };
    let rules = config["rules"].as_array().cloned().unwrap_or_default();
    let (mut commands, mut uncovered, mut tests): (Vec<String>, Vec<String>, Vec<String>) =
        (vec![], vec![], vec![]);
    for name in changed_files(folder)? {
        let before = commands.len();
        for rule in &rules {
            if rule["changed"]
                .as_str()
                .and_then(glob)
                .is_some_and(|g| g.is_match(&name))
            {
                commands.extend(rule["run"].as_str().map(str::to_string));
            }
        }
        if commands.len() > before {
            continue;
        }
        let path = Path::new(&name);
        let mut found = vec![];
        if rules.is_empty() && path.extension().is_some_and(|e| e == "py") {
            let stem = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            if stem.starts_with("test_") {
                found.push(folder.join(path));
            } else {
                find(folder, &format!("test_{stem}.py"), 0, &mut found);
            }
        }
        let found: Vec<String> = found
            .iter()
            .filter(|f| f.exists())
            .filter_map(|f| f.strip_prefix(folder).ok())
            .map(|f| f.to_string_lossy().replace('\\', "/"))
            .collect();
        if found.is_empty() || found.len() > MANY {
            uncovered.push(name); // too many is said, never quietly cut short
        } else {
            tests.extend(found);
        }
    }
    // The same one can come from files that are not neighbours in the list.
    let mut seen = std::collections::HashSet::new();
    tests.retain(|x| seen.insert(x.clone()));
    if !tests.is_empty() {
        let quoted: Vec<String> = tests.iter().map(|t| format!("\"{t}\"")).collect();
        commands.push(format!(
            "python -m pytest --verbosity=0 {}",
            quoted.join(" ")
        ));
    }
    if let (false, Some(full)) = (uncovered.is_empty(), config["full"].as_str()) {
        commands = vec![full.to_string()];
    }
    // The same one can come from files that are not neighbours in the list.
    let mut seen = std::collections::HashSet::new();
    commands.retain(|x| seen.insert(x.clone()));
    uncovered.truncate(20);
    Ok(json!({"commands": commands, "not_covered": uncovered}))
}

/// The program to start the monitor with.  An update moves the running connector's file aside, so this is always
/// the "spine.exe" now in its folder, never an older copy.
fn installed(running: PathBuf) -> PathBuf {
    let aside = running.extension().is_some_and(|e| e == "old");
    if aside {
        running.with_file_name("spine.exe")
    } else {
        running
    }
}

// An update leaves connectors running (see the installer), so an older one talks to a newer monitor until Claude
// restarts.  Only add to what the monitor answers; never rename or remove what a connector reads.

// ---- the tools --------------------------------------------------------------------------------------------------

impl Mcp {
    fn port(&self) -> u16 {
        std::env::var("SPINE_PORT")
            .ok()
            .and_then(|p| p.parse::<u16>().ok())
            .filter(|p| *p > 0)
            .or_else(|| {
                std::fs::read_to_string(self.data.join("port"))
                    .ok()
                    .and_then(|p| p.trim().parse().ok())
            })
            .unwrap_or(8765)
    }

    fn get(&self, path: &str) -> Option<Value> {
        self.request("GET", path, 10).ok()
    }

    /// One HTTP call to the monitor on this PC.  `Err`: "down" (nothing answers), "refused" (it said no) or "garbled".
    fn request(&self, method: &str, path: &str, read_seconds: u64) -> Result<Value, &'static str> {
        let port = self.port();
        let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        if path.len() > 12_000 {
            return Err("too_long"); // the monitor reads 16 KB of request and a start sends its arguments in the path
        }
        let mut s =
            TcpStream::connect_timeout(&address, Duration::from_millis(500)).map_err(|_| "down")?;
        s.set_read_timeout(Some(Duration::from_secs(read_seconds)))
            .map_err(|_| "down")?;
        // The token goes only with a request that starts or ends something, never to whatever answers a read.
        let token = if method == "POST" {
            crate::control::read_token(&self.data)
        } else {
            String::new()
        };
        write!(
            s,
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Monitor: 1\r\nX-Spine-Control: {token}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .map_err(|_| "down")?;
        let mut answer = String::new();
        s.take(4_000_000)
            .read_to_string(&mut answer)
            .map_err(|_| "down")?;
        if answer.starts_with("HTTP/1.1 413") {
            return Err("too_long");
        }
        if answer.starts_with("HTTP/1.1 403") {
            return Err("refused");
        }
        let body = answer.split_once("\r\n\r\n").ok_or("garbled")?.1;
        serde_json::from_str(body).map_err(|_| "garbled")
    }

    /// Whether the monitor answers, without starting it.
    fn up(&self) -> bool {
        self.request("GET", "/health", 3)
            .is_ok_and(|v| v["app"] == "spine")
    }

    /// The user pressed Stop (or Claude did): nothing brings Spine back but a deliberate start.
    fn stopped_on_purpose(&self) -> bool {
        self.data.join("stopped").exists()
    }

    /// Starts the monitor when nothing answers.
    fn running(&self) -> bool {
        // A monitor that does not answer in a few seconds is not answering: never wait long for it.
        let ours = || self.up();
        if ours() {
            return true;
        }
        if let Some(exe) = std::env::current_exe().ok().map(installed) {
            let _ = Command::new(exe)
                .args(["--background", "--unless-stopped"])
                .creation_flags(NO_WINDOW)
                .spawn();
        }
        let end = std::time::Instant::now() + Duration::from_secs(12);
        while std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(300));
            if ours() {
                return true;
            }
            // Stop was pressed just now: the start above ends by itself.
            if self.stopped_on_purpose() {
                return false;
            }
        }
        false
    }

    fn view(&self) -> Value {
        self.get("/view").unwrap_or_default()
    }

    fn fixes(&self) -> Map<String, Value> {
        read_text(&self.data.join("fixes.json"))
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// The notes, to be saved over.  A damaged file is kept aside whole; `None` when it cannot be read or moved, and
    /// then it is left alone.
    fn fixes_to_change(&self) -> Option<Map<String, Value>> {
        let path = self.data.join("fixes.json");
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Map::new()),
            Err(_) => return None,
        };
        let known = std::str::from_utf8(&bytes)
            .ok()
            .and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok());
        known.or_else(|| set_aside(&path).map(|_| Map::new()))
    }

    /// Written whole beside the old file and then put in its place.
    fn save_fixes(&self, known: &Map<String, Value>) -> bool {
        let _ = std::fs::create_dir_all(&self.data);
        let spare = self
            .data
            .join(format!("fixes.json.{}.tmp", std::process::id()));
        let saved = serde_json::to_string_pretty(known).is_ok_and(|t| {
            std::fs::File::create(&spare)
                .and_then(|mut f| {
                    f.write_all(t.as_bytes())?;
                    f.sync_all()
                })
                .and_then(|()| std::fs::rename(&spare, self.data.join("fixes.json")))
                .is_ok()
        });
        if !saved {
            let _ = std::fs::remove_file(&spare);
        }
        saved
    }

    /// A digest: why, what to do, a few lines, and the fix noted last time.
    fn failure(&self, found: &Value) -> Value {
        let why = found["reason"]
            .as_str()
            .or_else(|| found["why"].as_str())
            .unwrap_or("");
        let mut out = json!({"step": found["step"], "kind": found["category"], "why": why, "next": found["next"],
                             "lines": digest(&texts(&found["lines"]))});
        // How many tests passed and failed so far: the count that was asked for with the first error.
        if let Some(counts) = test_counts(&self.view()["run"]) {
            out["tests"] = counts;
        }
        // Looking at a failure changes nothing on disk.
        let known = self.fixes();
        let sig = signature(why);
        if let Some(fix) = known
            .get(&sig)
            .filter(|_| !generic(&sig))
            .and_then(|e| e["fix"].as_str())
        {
            out["known_fix"] = json!(fix);
        }
        out
    }

    fn build_status(&self) -> Value {
        let view = self.view();
        let run = &view["run"];
        if run.is_null() {
            return json!({"run": null, "hint": "Nothing has run yet. A build is followed when it is wrapped with check.py, or its log is added with watch_log."});
        }
        let mut out = Map::new();
        for key in [
            "state",
            "kind",
            "step",
            "elapsed",
            "percent",
            "left",
            "quiet_for",
            "no_estimate",
            "finish",
        ] {
            if !run[key].is_null() {
                out.insert(key.into(), run[key].clone());
            }
        }
        if let Some(counts) = test_counts(run) {
            out.insert("tests".into(), counts);
        }
        out.insert("now".into(), run["sub_label"].clone());
        let steps: Vec<Value> = run["steps"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|s| json!({"name": s["name"], "state": s["state"], "seconds": s["seconds"], "usual": s["usual"]}))
            .collect();
        out.insert("steps".into(), json!(steps));
        let errors = view["incidents"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|i| i["severity"] == "error")
            .count();
        out.insert("errors_so_far".into(), json!(errors));
        out.insert("alerts".into(), json!(alerts(&view["alerts"])));
        if let Some(finish) = run["finish"].as_f64() {
            out.insert(
                "seconds_to_finish".into(),
                json!((finish - now()).max(0.0).round()),
            );
        }
        Value::Object(out)
    }

    fn wait(&self, minutes: f64) -> Value {
        let look = || {
            let view = self.view();
            let errors: Vec<Value> = view["incidents"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|i| i["severity"] == "error")
                .cloned()
                .collect();
            let stalls: HashSet<String> = view["alerts"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| a["kind"].as_str())
                .filter(|k| ["hung", "slow", "ram"].contains(k))
                .map(str::to_string)
                .collect();
            let running: HashSet<String> = self
                .get("/runs")
                .and_then(|r| r.as_array().cloned())
                .unwrap_or_default()
                .iter()
                .filter(|r| r["state"] == "running")
                .filter_map(|r| r["id"].as_str().map(str::to_string))
                .collect();
            let latest = self
                .get("/errors/latest")
                .map(|v| v["error"].clone())
                .unwrap_or_default();
            (
                view["run"]["state"] == "running",
                errors,
                stalls,
                running,
                latest,
            )
        };
        let woke = |why: &str, mut rest: Value| {
            rest["woke"] = json!(why);
            rest
        };
        let (live, errors, stalls, mut running, latest) = look();
        if live {
            if let Some(first) = errors.first() {
                return woke("error", self.failure(first)); // it already failed
            }
        }
        let end = now() + minutes.clamp(0.0, 9.0) * 60.0;
        while now() < end {
            std::thread::sleep(Duration::from_secs(2));
            let (_, _, new_stalls, new_running, newest) = look();
            // A withdrawn report makes an older error the latest one: that is not news.
            let told = |e: &Value| (e["id"].clone(), e["time"].clone());
            if told(&newest) != told(&latest) && newest["time"].as_str() >= latest["time"].as_str()
            {
                return woke("error", self.failure(&newest));
            }
            let finished = self
                .get("/runs")
                .and_then(|r| r.as_array().cloned())
                .unwrap_or_default();
            if finished.iter().any(|r| {
                r["state"] != "running" && r["id"].as_str().is_some_and(|i| running.contains(i))
            }) {
                let _ = &new_running;
                return woke("run ended", self.build_status());
            }
            if new_stalls.difference(&stalls).next().is_some() {
                return woke("stall", self.build_status());
            }
            running.extend(new_running);
        }
        woke("nothing new", self.build_status())
    }

    fn call(&self, name: &str, args: &Value) -> Option<Value> {
        // Calls run side by side now: the two that read a file, change it and write it back take turns.
        static WRITES: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _turn = matches!(name, "remember_fix" | "watch_log")
            .then(|| WRITES.lock().unwrap_or_else(|e| e.into_inner()));
        let text = |key: &str| args[key].as_str().unwrap_or("");
        Some(match name {
            "build_status" => self.build_status(),
            "wait_for_first_error" => self.wait(args["minutes"].as_f64().unwrap_or(4.0)),
            "latest_failure" => {
                let found = self
                    .get("/errors/latest")
                    .map(|v| v["error"].clone())
                    .unwrap_or_default();
                if found.is_null() {
                    json!({"error": null})
                } else {
                    self.failure(&found)
                }
            }
            "run_errors" => {
                let view = self.view();
                let problems: Vec<Value> = view["incidents"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|i| {
                        let mut f = self.failure(i);
                        f["severity"] = i["severity"].clone();
                        f
                    })
                    .collect();
                let mut out = json!({"state": view["run"]["state"], "problems": problems});
                let d = &view["run"]["diagnosis"];
                if !d.is_null() {
                    out["diagnosis"] = json!({"step": d["step"], "why": d["why"], "next": d["next"],
                                              "lines": digest(&texts(&d["lines"]))});
                }
                out
            }
            "slow_spots" => {
                let v = self.get("/slow").unwrap_or_default();
                json!({"now": alerts(&v["now"]), "this_run": v["this_run"],
                       "usual_seconds_of_biggest_steps": v["biggest_steps_usual_seconds"],
                       "last_report": v["last_report"].as_str().unwrap_or("").lines().collect::<Vec<_>>()})
            }
            "runs_history" => {
                let runs: Vec<Value> = self
                    .get("/runs")
                    .and_then(|r| r.as_array().cloned())
                    .unwrap_or_default()
                    .iter()
                    .take(10)
                    .map(|r| {
                        json!({"state": r["state"], "kind": r["kind"], "step": r["step"],
                                    "started": r["started"], "elapsed": r["elapsed"]})
                    })
                    .collect();
                json!({"runs": runs})
            }
            "watch_status" => {
                let running: Vec<Value> = self
                    .get("/runs")
                    .and_then(|r| r.as_array().cloned())
                    .unwrap_or_default()
                    .iter()
                    .filter(|r| r["state"] == "running")
                    .map(|r| json!({"kind": r["kind"], "step": r["step"], "elapsed": r["elapsed"]}))
                    .collect();
                json!({"running_now": running, "logs_added": self.watched().len(),
                       "hint": "If your build is not in running_now, wrap it with check.py run, or call watch_log with its log file."})
            }
            "watch_log" => self.watch_log(text("path")),
            "remember_fix" => {
                let note = text("note").trim();
                let latest = self
                    .get("/errors/latest")
                    .map(|v| v["error"]["reason"].clone())
                    .unwrap_or_default();
                let why = latest.as_str().unwrap_or("");
                let wanted = !note.is_empty() && !why.is_empty() && !generic(&signature(why));
                let known = wanted.then(|| self.fixes_to_change()).flatten();
                let saved = known.is_some_and(|mut known| {
                    let entry = known
                        .entry(signature(why))
                        .or_insert_with(|| json!({"reason": cut(why, 300), "times": 1}));
                    entry["fix"] = json!(cut(note, 500));
                    // check.py forgets the oldest first, and goes by this: the file itself is sorted by name here.
                    entry["at"] = json!(monitor_core::text::now().round() as u64);
                    self.save_fixes(&known)
                });
                json!({"saved": saved})
            }
            "slowness_log" => self.slowness(text("run")),
            "resume_plan" => {
                let saved: Map<String, Value> = read_text(&self.data.join("checkpoints.json"))
                    .and_then(|t| serde_json::from_str(&t).ok())
                    .unwrap_or_default();
                let runs: Vec<Value> = saved
                    .values()
                    .filter(|e| e["exit"] != 0 || e["pending"].as_bool() == Some(true))
                    .map(|e| json!({"name": e["name"], "when": e["when"], "done": e["done"], "failed": e["failed"]}))
                    .collect();
                json!({"unfinished": runs, "how": "In the project folder run: check.py resume (add --dry to see it first)."})
            }
            "affected_plan" => {
                let folder = Path::new(text("folder"));
                if folder.is_dir() {
                    plan(folder).unwrap_or_else(|e| json!({"error": e}))
                } else {
                    json!({"error": "Give the project folder."})
                }
            }
            _ => return None,
        })
    }

    fn watched(&self) -> Vec<String> {
        monitor_core::history::read_list(&self.data.join("watch.txt"))
    }

    /// The newest slowness report, or one run's.  Only its fixed fields are passed on: numbers, set words and ids.
    fn slowness(&self, run: &str) -> Value {
        let id = |s: &str| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit());
        let name = if id(run) { run } else { "latest" };
        let file = self.data.join("slowness").join(format!("{name}.json"));
        let v: Value = read_text(&file)
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        if v["v"] != 1 {
            return json!({"error": "No report yet. Run the build through check.py."});
        }
        let number = |x: &Value| x.as_i64().map_or(Value::Null, |n| json!(n));
        let word = |x: &Value, allowed: &[&str]| {
            x.as_str()
                .filter(|w| allowed.contains(w))
                .map_or(Value::Null, |w| json!(w))
        };
        let ident = |x: &Value| {
            x.as_str()
                .filter(|s| id(s))
                .map_or(Value::Null, |s| json!(s))
        };
        let top: Vec<Value> = v["top"]
            .as_array()
            .into_iter()
            .flatten()
            .take(3)
            .map(|s| {
                json!({"id": ident(&s["id"]), "signal": word(&s["signal"], &["wall", "stage", "test", "cargo", "io"]),
                       "ms": number(&s["ms"]), "median_ms": number(&s["median_ms"]), "excess_ms": number(&s["excess_ms"]),
                       "n": number(&s["n"]),
                       "next": word(&s["next"], &["compare_inputs", "inspect_stage", "profile_test", "compare_rebuilds", "measure_io"])})
            })
            .collect();
        let check = &v["verify"];
        let verify = if check.is_object() {
            json!({"of": ident(&check["of"]), "result": word(&check["result"], &["better", "worse", "inconclusive", "unconfirmed"]),
                   "wall_saved_ms": number(&check["wall_saved_ms"]), "target_saved_ms": number(&check["target_saved_ms"])})
        } else {
            Value::Null
        };
        json!({"run": ident(&v["run"]), "exit": number(&v["exit"]), "ms": number(&v["ms"]),
               "baseline_ms": number(&v["baseline_ms"]), "n": number(&v["n"]),
               "status": word(&v["status"], &["slow", "usual", "unknown"]), "crates": number(&v["crates"]),
               "crates_usual": number(&v["crates_usual"]), "top": top, "verify": verify,
               "names": "check.py resolve <run> shows the names, on this PC only."})
    }

    /// Adds one log file to what Spine follows: only Spine's own list is changed.
    fn watch_log(&self, path: &str) -> Value {
        let full = std::path::absolute(path).unwrap_or_default();
        let ok = full.extension().and_then(|e| e.to_str()).is_some_and(|e| {
            ["log", "err", "out"]
                .iter()
                .any(|k| e.eq_ignore_ascii_case(k))
        });
        // No network or device paths, and nothing that could add a second line to the list.
        let text = full.to_string_lossy();
        let local = text.as_bytes().get(1) == Some(&b':') && !path.chars().any(char::is_control);
        if path.is_empty() || !ok || !local {
            return json!({"watching": false, "why": "Give the path of a .log, .err or .out file the build writes to."});
        }
        let full = full.to_string_lossy().into_owned();
        if !self.watched().contains(&full) {
            let _ = std::fs::create_dir_all(&self.data);
            // A list edited by hand may not end with a new line: the path would stick to the last one.
            let list = self.data.join("watch.txt");
            let mut added = add_line(&list, &full);
            if added && !self.watched().contains(&full) {
                // Two encodings in one file (Spine 0.9.5 and older added UTF-8 to a UTF-16 list) can make a new line
                // unreadable: the list is written anew with what can be read, and the old one kept beside it.
                let mut lines = self.watched();
                lines.push(full.clone());
                added = std::fs::copy(&list, self.data.join("watch-damaged.txt")).is_ok()
                    && std::fs::write(&list, lines.join("\n") + "\n").is_ok();
            }
            if !added {
                return json!({"watching": false, "why": "Spine could not write its list of watched files."});
            }
        }
        json!({"watching": true, "note": "The file may appear later. Spine picks it up within a few seconds."})
    }

    fn handle(&self, message: &Value) -> Option<Value> {
        let params = &message["params"];
        Some(match message["method"].as_str()? {
            "initialize" => json!({
                "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2024-11-05"),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "spine", "version": env!("CARGO_PKG_VERSION")},
            }),
            "ping" => json!({}),
            "tools/list" => json!({"tools": tools()}),
            "tools/call" => {
                let answer = |text: String, error: bool| json!({"content": [{"type": "text", "text": text}], "isError": error});
                let name = params["name"].as_str().unwrap_or("");
                if drive::TOOLS.contains(&name) {
                    let said = self.control(name, &params["arguments"]);
                    let failed = said["ok"] == false;
                    return Some(answer(
                        scrub_answer(said, &hide_words(&self.data)).to_string(),
                        failed,
                    ));
                }
                // After a Stop, the reading tools say so instead of quietly bringing Spine back.
                if self.stopped_on_purpose() && !self.up() {
                    let said = json!({"ok": false, "error": "stopped", "hint": "Spine was stopped on purpose. Call the service tool with action start."});
                    return Some(answer(said.to_string(), true));
                }
                if !self.running() {
                    return Some(answer("Spine is not running.".into(), true));
                }
                match self.call(params["name"].as_str().unwrap_or(""), &params["arguments"]) {
                    Some(result) => answer(
                        scrub_all(result, &hide_words(&self.data)).to_string(),
                        false,
                    ),
                    None => answer("No such tool.".into(), true),
                }
            }
            _ => return None,
        })
    }
}

fn alerts(list: &Value) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .map(|a| {
            format!(
                "{} Cause: {}",
                a["text"].as_str().unwrap_or(""),
                a["cause"].as_str().unwrap_or("")
            )
        })
        .collect()
}

/// One argument of a tool: (name, type, help).  A type of "array" is a list of strings.
type Arg = (&'static str, &'static str, &'static str);

/// (name, what it does, its arguments, whether it only reads)
type Tool = (&'static str, &'static str, &'static [Arg], bool);

const TOOLS: [Tool; 12] = [
    ("slowness_log", "Where and why the last wrapped run was slow, compared with earlier runs of the same command.",
     &[("run", "string", "A run id from check.py; empty for the latest.")], true),
    (
        "resume_plan",
        "Runs that failed or were cut off, and what resuming would still have to do.",
        &[],
        true,
    ),
    (
        "build_status",
        "Where the current or last build is: state, step, percent, time left, step times, stalls.",
        &[],
        true,
    ),
    (
        "wait_for_first_error",
        "Blocks until the first error, a stall or the end of a run. Use this instead of polling.",
        &[(
            "minutes",
            "number",
            "How long to wait at most (default 4, up to 9).",
        )],
        true,
    ),
    (
        "latest_failure",
        "The last failure: step, plain reason, what to do, the lines around it.",
        &[],
        true,
    ),
    (
        "run_errors",
        "Every error and warning of the current or last run.",
        &[],
        true,
    ),
    (
        "slow_spots",
        "What is slow or stuck now, the usual step times and the last slow report.",
        &[],
        true,
    ),
    (
        "runs_history",
        "The last ten runs: how each ended and how long it took.",
        &[],
        true,
    ),
    (
        "watch_status",
        "Whether Spine is following the build you are running.",
        &[],
        true,
    ),
    (
        "watch_log",
        "Makes Spine follow a log file your build writes.",
        &[(
            "path",
            "string",
            "Full path of the .log, .err or .out file.",
        )],
        false,
    ),
    (
        "remember_fix",
        "After fixing a failure, note in one line what fixed it. Spine shows it next time.",
        &[("note", "string", "What fixed it, one line.")],
        false,
    ),
    (
        "affected_plan",
        "Which checks the changed files need, instead of the whole build.",
        &[("folder", "string", "The project folder (a git repository).")],
        true,
    ),
];

fn schema(kind: &str, help: &str) -> Value {
    match kind {
        "array" => json!({"type": "array", "items": {"type": "string"}, "description": help}),
        _ => json!({"type": kind, "description": help}),
    }
}

fn tools() -> Vec<Value> {
    let mut list: Vec<Value> = TOOLS
        .iter()
        .map(|(name, about, arguments, reads)| {
            let mut properties = Map::new();
            for (key, kind, help) in *arguments {
                properties.insert((*key).into(), schema(kind, help));
            }
            json!({"name": name, "description": about, "inputSchema": {"type": "object", "properties": properties},
                   "annotations": {"readOnlyHint": reads}})
        })
        .collect();
    list.extend(drive::specs());
    list
}

/// Tool calls answered at the same time.  Calls that wait (`run_wait`, `wait_for_first_error`) have fewer places than
/// all calls together, so abandoned waits can never leave no room for a stop, a status or a question.
const MOST_CALLS: usize = 32;
const MOST_WAITS: usize = 8;

/// A place among the calls in flight; given back when the call ends, however it ends.
struct Place {
    all: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    waits: Option<std::sync::Arc<std::sync::atomic::AtomicUsize>>,
}

impl Drop for Place {
    fn drop(&mut self) {
        self.all.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        if let Some(waits) = &self.waits {
            waits.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

/// Reads one JSON message per line until the client goes away.  A tool call runs on a thread of its own and its answer
/// is written whole when it is ready, in whatever order they finish (JSON-RPC matches them by id).
pub fn serve(data: PathBuf) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let mcp = Arc::new(Mcp { data });
    let out = Arc::new(std::sync::Mutex::new(std::io::stdout()));
    let (all, waits) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let answer = {
        let out = out.clone();
        move |id: Value, result: Option<Value>| {
            let mut reply = json!({"jsonrpc": "2.0", "id": id});
            match result {
                Some(result) => reply["result"] = result,
                None => reply["error"] = json!({"code": -32601, "message": "not supported"}),
            }
            let mut out = out.lock().unwrap_or_else(|e| e.into_inner());
            writeln!(out, "{reply}").and_then(|()| out.flush()).is_ok()
        }
    };
    let said = |error: &str, hint: &str| {
        let said = json!({"ok": false, "error": error, "hint": hint});
        json!({"content": [{"type": "text", "text": said.to_string()}], "isError": true})
    };
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if message.get("id").is_none() {
            continue;
        }
        if message["method"] != "tools/call" {
            if !answer(message["id"].clone(), mcp.handle(&message)) {
                break;
            }
            continue;
        }
        let waiting = matches!(
            message["params"]["name"].as_str(),
            Some("run_wait" | "wait_for_first_error")
        );
        // Taken before the answer is known, given back by `Place` when the thread is done with it.
        let mut place = Place {
            all: all.clone(),
            waits: None,
        };
        let over_all = all.fetch_add(1, Ordering::SeqCst) >= MOST_CALLS;
        let over_waits = waiting && !over_all && {
            place.waits = Some(waits.clone());
            waits.fetch_add(1, Ordering::SeqCst) >= MOST_WAITS
        };
        let full = over_all || over_waits;
        if full {
            drop(place);
            let told = said(
                "busy",
                "Too many tool calls are waiting at once. Wait for one to finish; stops and status questions still get through.",
            );
            if !answer(message["id"].clone(), Some(told)) {
                break;
            }
            continue;
        }
        let (mcp, answer) = (mcp.clone(), answer.clone());
        std::thread::spawn(move || {
            let _place = place;
            // A call that panics still gets an answer, and its place comes back.
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| mcp.handle(&message)))
                    .unwrap_or_else(|_| Some(said_panic()));
            answer(message["id"].clone(), result);
        });
    }
}

fn said_panic() -> Value {
    let said = json!({"ok": false, "error": "garbled", "hint": "That call failed inside Spine. Try again in a moment."});
    json!({"content": [{"type": "text", "text": said.to_string()}], "isError": true})
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_allow_command_reaches_the_user_whole_and_nothing_else_escapes_the_scrub() {
        use super::{scrub_all, scrub_answer};
        use serde_json::json;
        let command =
            r#"spine --allow "$env:USERPROFILE\code\my app" --worktrees "D:\work trees\app""#;
        let said = json!({"ok": false, "error": "folder_not_allowed", "command_for_the_user": command,
            "hint": format!("x {command}"), "log": r"C:\Users\someone\secret\run.log"});
        // What used to arrive: the folder gone, so the command could not be run.
        let before = scrub_all(said.clone(), &[]);
        assert!(!before["command_for_the_user"]
            .as_str()
            .unwrap()
            .contains("my app"));
        let out = scrub_answer(said.clone(), &["elsewhere".to_string()]);
        assert_eq!(out["command_for_the_user"], command);
        assert!(out["hint"].as_str().unwrap().ends_with(command), "{out}");
        assert_eq!(out["log"], "<path>");
        // A folder whose name holds a word the user keeps hidden stays hidden, in the command and in the hint.
        let out = scrub_answer(said, &["APP".to_string()]);
        let all = out.to_string();
        assert!(
            !all.contains("my app") && !all.contains("work trees"),
            "{all}"
        );
        assert!(
            out["hint"].as_str().unwrap().contains("keep hidden"),
            "{all}"
        );
        // Only that command is let through: anything else under the same key is scrubbed like the rest.
        for other in [
            r"C:\Users\someone\notes.txt",
            "spine --stop C:\\x\\y",
            "spine --allow \"C:\\a\"\nC:\\b\\c",
        ] {
            let out = scrub_answer(json!({"command_for_the_user": other}), &[]);
            assert!(
                out["command_for_the_user"]
                    .as_str()
                    .unwrap()
                    .contains("<path>"),
                "{out}"
            );
            assert!(out.get("hint").is_none());
        }
    }

    #[test]
    fn test_counts_say_passed_and_failed() {
        use super::test_counts;
        use serde_json::json;
        let c = test_counts(&json!({"tests": {"done": 5, "failed": 2}})).unwrap();
        assert_eq!(
            (
                c["passed"].as_u64(),
                c["failed"].as_u64(),
                c["ran"].as_u64()
            ),
            (Some(3), Some(2), Some(5))
        );
        // a failed count with nothing else (a log that only said so) still reads sensibly
        let c = test_counts(&json!({"tests": {"done": 0, "failed": 1}})).unwrap();
        assert_eq!(
            (c["passed"].as_u64(), c["ran"].as_u64()),
            (Some(0), Some(1))
        );
        assert!(test_counts(&json!({"tests": {"done": 0, "failed": 0}})).is_none());
        assert!(test_counts(&json!({})).is_none());
    }

    use super::*;

    #[test]
    fn a_hand_edited_watch_list_without_a_last_new_line_still_gets_its_own_line() {
        let data = std::env::temp_dir().join(format!("spine-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        assert!(std::fs::create_dir_all(&data).is_ok());
        assert!(std::fs::write(data.join("watch.txt"), "C:\\one\\lpt1.log").is_ok());
        let mcp = Mcp { data: data.clone() };
        let said = mcp.watch_log("C:\\two\\app.log");
        assert_eq!(said["watching"], true, "{said}");
        let list = std::fs::read_to_string(data.join("watch.txt")).unwrap_or_default();
        assert_eq!(
            list.lines().collect::<Vec<_>>(),
            ["C:\\one\\lpt1.log", "C:\\two\\app.log"]
        );
        let _ = std::fs::remove_dir_all(&data);
    }

    /// `"C:\one\a.log" > watch.txt` in Windows PowerShell makes a UTF-16 file; the whole list used to be ignored.
    #[test]
    fn a_watch_list_made_by_powershell_is_read_and_added_to() {
        let data = std::env::temp_dir().join(format!("spine-wide-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        assert!(std::fs::create_dir_all(&data).is_ok());
        let made: Vec<u8> = "\u{feff}C:\\one\\caf\u{e9}.log\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(std::fs::write(data.join("watch.txt"), made).is_ok());
        let mcp = Mcp { data: data.clone() };
        assert_eq!(mcp.watched(), ["C:\\one\\caf\u{e9}.log"]);
        assert_eq!(mcp.watch_log("C:\\two\\app.log")["watching"], true);
        assert_eq!(
            mcp.watched(),
            ["C:\\one\\caf\u{e9}.log", "C:\\two\\app.log"]
        );
        // As 0.9.5 left it: an odd number of UTF-8 bytes after UTF-16, so whatever follows is out of step.
        let mut mixed: Vec<u8> = "\u{feff}C:\\one.log\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        mixed.extend(b"C:\\b.log\n");
        assert_eq!(mixed.len() % 2, 1);
        assert!(std::fs::write(data.join("watch.txt"), &mixed).is_ok());
        assert_eq!(mcp.watch_log("C:\\three.log")["watching"], true);
        for path in ["C:\\one.log", "C:\\three.log"] {
            assert!(mcp.watched().iter().any(|l| l == path), "{path} is lost");
        }
        assert!(std::fs::read(data.join("watch-damaged.txt")).is_ok_and(|b| b.starts_with(&mixed)));
        // One line in an old Windows encoding does not lose the others.
        assert!(std::fs::write(data.join("watch.txt"), b"C:\\caf\xe9.log\nC:\\b.log\n").is_ok());
        assert_eq!(mcp.watched().last().map(String::as_str), Some("C:\\b.log"));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_damaged_note_file_is_kept_whole_and_a_new_note_still_saved() {
        let data = std::env::temp_dir().join(format!("spine-fixes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        assert!(std::fs::create_dir_all(&data).is_ok());
        let mcp = Mcp { data: data.clone() };
        assert!(std::fs::write(data.join("fixes.json"), "{\"old note\": {\"fi").is_ok());
        let mut known = mcp.fixes_to_change().unwrap_or_default();
        assert!(known.is_empty());
        known.insert("new".into(), json!({"fix": "did it"}));
        assert!(mcp.save_fixes(&known));
        assert_eq!(mcp.fixes()["new"]["fix"], "did it");
        let kept: Vec<_> = std::fs::read_dir(&data)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("fixes.bad-"))
            .filter_map(|e| std::fs::read_to_string(e.path()).ok())
            .collect();
        assert_eq!(kept, ["{\"old note\": {\"fi"]);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_rule_matches_the_names_check_py_matches() {
        for (pattern, name, fits) in [
            ("src/*", "src/a/b.rs", true),
            ("src/[ab].rs", "src/b.rs", true),
            ("src/[!ab].rs", "src/b.rs", false),
            ("src/[!ab].rs", "src/c.rs", true),
            ("src/v[0-9].rs", "src/v7.rs", true),
            ("src/?.rs", "src/ab.rs", false),
        ] {
            let found = glob(pattern).is_some_and(|g| g.is_match(name));
            assert_eq!(found, fits, "{pattern} {name}");
        }
    }

    #[test]
    fn a_plan_names_every_test_file_and_files_with_accents() {
        let folder = std::env::temp_dir().join(format!("spine-plan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        for n in 0..7 {
            assert!(std::fs::create_dir_all(folder.join(format!("p{n}"))).is_ok());
            assert!(std::fs::write(folder.join(format!("p{n}/test_cart.py")), "").is_ok());
        }
        let git = |args: &[&str]| {
            let done = Command::new("git")
                .arg("-C")
                .arg(&folder)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                // Its own console: another test sends Ctrl+C to the one these tests share.
                .creation_flags(NO_WINDOW)
                .args(args)
                .output();
            assert!(
                done.as_ref().is_ok_and(|d| d.status.success()),
                "{args:?}: {done:?}"
            );
        };
        git(&["init", "-q"]);
        git(&["add", "-A"]);
        git(&["commit", "-qm", "x"]);
        assert!(std::fs::write(folder.join("cart.py"), "").is_ok());
        let said = plan(&folder).unwrap_or_default();
        let command = said["commands"][0].as_str().unwrap_or("").to_string();
        assert_eq!(command.matches("test_cart.py").count(), 7, "{said}");
        let rules = r#"{"rules": [{"changed": "m\u00fcller *", "run": "npm test"}, {"changed": "*", "run": "other"}]}"#;
        assert!(std::fs::write(folder.join(".spine.json"), rules).is_ok());
        assert!(std::fs::write(folder.join("m\u{fc}ller one.txt"), "").is_ok());
        let said = plan(&folder).unwrap_or_default();
        assert!(texts(&said["commands"]).contains(&"npm test"), "{said}");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn nothing_private_leaves() {
        let line = r"FAILED C:\Users\someone\proj\tests\test_cart.py::test_total token=abc123 a@b.co Secretname ghp_abcdefghijklmnopqrstuvwxyz";
        let out = scrub(line, &["secretname".to_string()]);
        for gone in [
            "someone",
            "test_cart",
            "abc123",
            "a@b.co",
            "Secretname",
            "ghp_",
        ] {
            assert!(!out.contains(gone), "{gone} left in {out}");
        }
    }

    #[test]
    fn bare_failure_text_never_gets_a_remembered_fix() {
        for bare in [
            "Error",
            "error: build failed",
            "Process exited with exit code 1",
            "The command failed with exit code 2",
            "FAILED",
            "A step stopped with an error; the lines below show it.",
            "The run stopped without saying it finished (closed, killed or crashed).",
        ] {
            assert!(
                generic(&signature(bare)),
                "{bare} is too bare to key a fix on"
            );
        }
        for specific in [
            "borrow of moved value: `config` (src/run.rs:214:18)",
            "Cannot find module 'left-pad'",
            "error[E0432]: unresolved import `serde_yaml`",
        ] {
            assert!(
                !generic(&signature(specific)),
                "{specific} says what went wrong"
            );
        }
    }

    #[test]
    fn the_same_failure_matches_across_days() {
        assert_eq!(
            signature(r"Error in C:\a\b.py line 12"),
            signature(r"Error in D:\x\y\b.py line 99")
        );
        assert_eq!(
            digest(&[
                "error: x 1",
                "error: x 2",
                "    quoted source",
                "E assert 1 == 2"
            ])
            .len(),
            2
        );
    }
}
