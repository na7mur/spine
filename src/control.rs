// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.

//! Letting Claude start and stop runs without a click.  Everything here is a gate or a bookkeeping rule: which folders
//! may start runs (only ones a person allowed), who may ask (a token only this user can read), how many at once, and
//! which processes Spine started and may therefore end.  The list of allowed folders is edited only from the command
//! line (`spine --allow`), never by the connector or the HTTP interface, so a client cannot give itself access.

use crate::service::Shared;
use monitor_core::history::read_text;
use monitor_core::text::{clean_names, cut};
use monitor_core::win::Process;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const NO_WINDOW: u32 = 0x0800_0000;
/// The control interface this build speaks, and the oldest it still answers.  `/health` reports both, so a connector
/// (which may be older or newer than this program: an update leaves the connector Claude started running) can pick the
/// highest version they share, or tell that there is none.  Level 2 (0.9.2): request ids give back the original run,
/// work folders, `request_id_reused` and the worktree refusals.  Anything that changes what a level-1 connector reads
/// must raise `MIN_LEVEL` only when it really cannot be answered any more.
pub const LEVEL: u32 = 2;
pub const MIN_LEVEL: u32 = 1;
/// What this build can do beyond the basics, in words a connector may look for.
pub const CAPS: [&str; 3] = ["request_ids", "worktrees", "concurrent_calls"];
/// Runs started this way at once, and starts per minute.
pub const MOST_LIVE: usize = 3;
pub const MOST_PER_MINUTE: usize = 20;
/// A start that has not shown a process yet is still believed this long.
const STARTING: f64 = 20.0;
/// A request id is remembered this long after it was used, so a repeated start gives back the original run.
const REMEMBER_REQUEST: f64 = 3600.0;

// ---- who may start what ------------------------------------------------------------------------------------------

/// One allowed folder.  `any_command`: a raw command may run there, not only the project's trusted profiles.
/// `worktrees`: one parent folder whose git worktrees of this project may run its named profiles (never raw commands).
#[derive(Clone, Debug, PartialEq)]
pub struct Allowed {
    pub root: PathBuf,
    pub any_command: bool,
    pub worktrees: Option<PathBuf>,
}

pub fn read_allowed(data: &Path) -> Vec<Allowed> {
    let config: Value = read_text(&data.join("config.json"))
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    config["allowed_folders"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| match entry {
            Value::String(path) => Some((path.as_str(), false, None)),
            Value::Object(_) => Some((
                entry["path"].as_str()?,
                entry["any_command"].as_bool().unwrap_or(false),
                entry["worktrees"].as_str().filter(|w| !w.is_empty()),
            )),
            _ => None,
        })
        .map(|(path, any_command, worktrees)| Allowed {
            root: PathBuf::from(path),
            any_command,
            worktrees: worktrees.map(PathBuf::from),
        })
        .collect()
}

/// A folder as it really is: no `..`, links and junctions followed, 8.3 names spelled out, drive letter paths only.
pub fn canonical_folder(raw: &str) -> Result<PathBuf, &'static str> {
    if raw.is_empty() || raw.len() > 1000 || raw.chars().any(char::is_control) {
        return Err("bad_folder");
    }
    let found = std::fs::canonicalize(raw).map_err(|_| "no_such_folder")?;
    let text = found.to_string_lossy().into_owned();
    // `\\?\C:\x` is how Windows spells a plain drive path after canonicalising; `\\?\UNC\..` and `\\.\..` are not drives.
    let plain = text.strip_prefix(r"\\?\").unwrap_or(&text);
    let bytes = plain.as_bytes();
    if !(bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'\\')
    {
        return Err("bad_folder");
    }
    let found = PathBuf::from(plain);
    found.is_dir().then_some(found).ok_or("no_such_folder")
}

fn parts(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n.to_string_lossy().to_lowercase()),
            Component::Prefix(p) => Some(p.as_os_str().to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect()
}

/// `path` is `root` or sits inside it, compared by whole folder names: `C:\proj` does not cover `C:\proj-evil`.
pub fn under(root: &Path, path: &Path) -> bool {
    let (root, path) = (parts(root), parts(path));
    !root.is_empty() && path.len() >= root.len() && path[..root.len()] == root[..]
}

/// Whether a run may start in `folder` (already canonical).  `raw`: with a command of its own, not a profile.
pub fn authorize(allowed: &[Allowed], folder: &Path, raw: bool) -> Result<(), &'static str> {
    let mut seen = false;
    for entry in allowed {
        // The root is made canonical too, so a junction used as the allowed root still covers what it leads to.
        let root =
            canonical_folder(&entry.root.to_string_lossy()).unwrap_or_else(|_| entry.root.clone());
        if under(&root, folder) {
            seen = true;
            if !raw || entry.any_command {
                return Ok(());
            }
        }
    }
    Err(if seen {
        "raw_command_not_allowed"
    } else {
        "folder_not_allowed"
    })
}

/// What a start was allowed as: the project's own folder, or a worktree of `project` in its approved work folder.
#[derive(Debug, PartialEq)]
pub struct Access {
    pub project: Option<PathBuf>,
}

/// `authorize`, and failing that the one-time approval of a work folder.  Inside a work folder only a folder git itself
/// lists as a worktree of the project counts, and only named profiles ever run: `raw` is refused whatever the project was
/// allowed.  The refusal says which of the cases it was, so the answer can name the one approval that would fix it.
pub fn authorize_run(
    allowed: &[Allowed],
    folder: &Path,
    raw: bool,
) -> Result<Access, &'static str> {
    let plain = authorize(allowed, folder, raw);
    if plain.is_ok() {
        // A worktree kept inside its project's own folder (say `.claude\worktrees`) is under the project too, but it is
        // still a worktree: its rule file counts when it is the one trusted for the project.  Raw commands are left as
        // they were.
        if !raw {
            for entry in allowed {
                let (Some(parent), Ok(root)) = (
                    entry.worktrees.as_ref(),
                    canonical_folder(&entry.root.to_string_lossy()),
                ) else {
                    continue;
                };
                let Ok(parent) = canonical_folder(&parent.to_string_lossy()) else {
                    continue;
                };
                if under(&parent, folder)
                    && crate::worktrees::verify(&root, &parent, folder).is_ok()
                {
                    return Ok(Access {
                        project: Some(root),
                    });
                }
            }
        }
        return Ok(Access { project: None });
    }
    let mut refusal = plain.unwrap_err();
    for entry in allowed {
        let (Some(parent), Ok(root)) = (
            entry.worktrees.as_ref(),
            canonical_folder(&entry.root.to_string_lossy()),
        ) else {
            continue;
        };
        let Ok(parent) = canonical_folder(&parent.to_string_lossy()) else {
            continue;
        };
        if !under(&parent, folder) {
            continue;
        }
        if raw {
            refusal = "raw_command_not_allowed";
            continue;
        }
        match crate::worktrees::verify(&root, &parent, folder) {
            Ok(_) => {
                return Ok(Access {
                    project: Some(root),
                })
            }
            Err(_) => refusal = "worktree_not_verified",
        }
    }
    // Not inside any approved work folder, but a worktree of an allowed project: approving its parent would fix it.
    if refusal == "folder_not_allowed"
        && allowed.iter().any(|e| {
            canonical_folder(&e.root.to_string_lossy())
                .is_ok_and(|root| crate::worktrees::belongs_to(&root, folder))
        })
    {
        refusal = "worktree_not_approved";
    }
    Err(refusal)
}

/// A profile is a name the project's `.spine.json` gives to a command.
pub fn valid_profile(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 40
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

/// The command as an argument list, never a shell string.
pub fn valid_argv(argv: &Value) -> Option<Vec<String>> {
    let list = argv.as_array()?;
    if list.is_empty() || list.len() > 64 {
        return None;
    }
    let out: Vec<String> = list
        .iter()
        .filter_map(|a| a.as_str().map(str::to_string))
        .collect();
    let fine = out.len() == list.len()
        && !out[0].trim().is_empty()
        && out.iter().all(|a| a.len() <= 4000 && !a.contains('\0'));
    fine.then_some(out)
}

/// What a window and its banner say: the thread, then the job, in plain words, however long Claude made them.
pub fn plain_title(title: &str, job: &str) -> String {
    let tidy = |s: &str| {
        let one: String = s
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        // Never starting with a dash: it is handed to a command line, where that could pass for an option.
        clean_names(
            one.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .trim_start_matches('-')
                .trim_start(),
        )
    };
    let (title, job) = (tidy(title), tidy(job));
    let joined = match (title.is_empty(), job.is_empty()) {
        (true, true) => String::new(),
        (false, true) => title,
        (true, false) => job,
        (false, false) => format!("{title} \u{b7} {job}"),
    };
    cut(&joined, 60).to_string()
}

// ---- the allowed list, edited from the command line only ---------------------------------------------------------

fn edit_config(data: &Path, change: impl FnOnce(&mut Vec<Value>)) -> Result<(), String> {
    let file = data.join("config.json");
    // Only a file that is not there counts as empty.  One that cannot be read, or is not UTF-8 (Windows PowerShell
    // writes UTF-16), is left exactly as it is: its other settings are not ours to lose.
    let text = match std::fs::read(&file) {
        Ok(bytes) => String::from_utf8(bytes)
            .map_err(|_| "config.json is not UTF-8 text; left as it was.".to_string())?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => {
            return Err(format!(
                "config.json could not be read ({e}); left as it was."
            ))
        }
    };
    let text = text.trim_start_matches('\u{feff}').trim();
    let mut config: Value = if text.is_empty() {
        json!({})
    } else {
        serde_json::from_str(text)
            .map_err(|_| "config.json is not valid JSON; left as it was.".to_string())?
    };
    let root = config
        .as_object_mut()
        .ok_or("config.json is not an object; left as it was.")?;
    let mut list = root
        .get("allowed_folders")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    change(&mut list);
    root.insert("allowed_folders".into(), Value::Array(list));
    std::fs::create_dir_all(data).map_err(|e| e.to_string())?;
    if file.exists() {
        // The first change keeps the file as it was.
        let keep = data.join("config.json.bak");
        if !keep.exists() {
            let _ = std::fs::copy(&file, keep);
        }
    }
    let side = data.join("config.json.new");
    std::fs::write(
        &side,
        serde_json::to_string_pretty(&config).unwrap_or_default(),
    )
    .map_err(|e| e.to_string())?;
    std::fs::rename(&side, &file).map_err(|e| e.to_string())
}

/// `spine --forget-access`, run by the uninstaller: the saved control token and the list of folders Claude may start
/// runs in go, because whoever installs Spine again must grant both afresh.  An update never runs this.  The rest of
/// config.json is left as it is.
pub fn forget_access(data: &Path) -> Result<(), String> {
    let _ = std::fs::remove_file(token_file(data));
    // Only a file that lists folders is touched: any other config.json stays exactly as the person wrote it.
    let lists_folders = std::fs::read_to_string(data.join("config.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok())
        .is_some_and(|v| v.get("allowed_folders").is_some());
    if lists_folders {
        edit_config(data, |list| list.clear())?;
    }
    // The first edit ever made to the file kept a copy of it: that copy may list the same folders.
    let keep = data.join("config.json.bak");
    if let Some(mut old) = std::fs::read_to_string(&keep)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok())
    {
        if old
            .as_object_mut()
            .is_some_and(|o| o.remove("allowed_folders").is_some())
        {
            std::fs::write(
                &keep,
                serde_json::to_string_pretty(&old).unwrap_or_default(),
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// `spine --allow FOLDER [--any-command]`.
pub fn allow(
    data: &Path,
    folder: &str,
    any_command: bool,
    worktrees: Option<&str>,
) -> Result<String, String> {
    let real =
        canonical_folder(folder).map_err(|e| format!("Not an existing local folder ({e})."))?;
    let shown = real.to_string_lossy().into_owned();
    // Allowing the project again (say, to add --any-command) keeps the work folder it already had.
    let kept = match worktrees {
        Some(_) => None,
        None => read_allowed(data)
            .into_iter()
            .find(|a| a.root.to_string_lossy().eq_ignore_ascii_case(&shown))
            .and_then(|a| a.worktrees)
            .map(|w| w.to_string_lossy().into_owned()),
    };
    // A work folder is only for a project that is a repository of its own, and has to be a place of its own.
    let parent = match worktrees {
        Some(raw) => {
            if !real.join(".git").is_dir() {
                return Err("--worktrees needs the folder of a git repository (the one with its own .git folder).".into());
            }
            Some(
                crate::worktrees::parent_for(&real, raw)?
                    .to_string_lossy()
                    .into_owned(),
            )
        }
        None => kept.clone(),
    };
    edit_config(data, |list| {
        list.retain(|e| {
            let path = e.as_str().or_else(|| e["path"].as_str()).unwrap_or("");
            !path.eq_ignore_ascii_case(&shown)
        });
        let mut entry = json!({"path": shown});
        if any_command {
            entry["any_command"] = json!(true);
        }
        if let Some(parent) = &parent {
            entry["worktrees"] = json!(parent);
        }
        list.push(entry);
    })?;
    Ok(format!(
        "Allowed {shown} ({}){}.",
        if any_command {
            "any command"
        } else {
            "profiles from .spine.json only"
        },
        parent.map_or(String::new(), |p| format!(
            ". Its git worktrees inside {p} run profiles only, and need no further approval{}",
            if kept.is_some() {
                " (the work folder approved before is kept; --disallow takes it away)"
            } else {
                ""
            }
        ))
    ))
}

/// `spine --trust FOLDER`: says yes to this very version of the folder's `.spine.json` (it asks again after any change).
/// The saving is done by Spine's check script, the one place that knows how trust is kept.
pub fn trust(data: &Path, folder: &str) -> Result<String, String> {
    let real =
        canonical_folder(folder).map_err(|e| format!("Not an existing local folder ({e})."))?;
    let python = find_python().ok_or("Python 3.10 or newer is needed to trust a rule file.")?;
    let check = find_check().ok_or("Spine's check script was not found next to the program.")?;
    let done = Command::new(python)
        .arg(check)
        .args(["trust", "--in"])
        .arg(&real)
        .env("SPINE_DATA", data)
        .creation_flags(NO_WINDOW)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    let said = String::from_utf8_lossy(&done.stdout).trim().to_string();
    if done.status.success() {
        Ok(said)
    } else {
        Err(format!("Could not trust it: {said}"))
    }
}

/// `spine --disallow FOLDER`.
pub fn disallow(data: &Path, folder: &str) -> Result<String, String> {
    let target = canonical_folder(folder)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| folder.to_string());
    let mut removed = 0;
    edit_config(data, |list| {
        let before = list.len();
        list.retain(|e| {
            let path = e.as_str().or_else(|| e["path"].as_str()).unwrap_or("");
            !path.eq_ignore_ascii_case(&target)
        });
        removed = before - list.len();
    })?;
    Ok(if removed > 0 {
        format!("Removed {target}.")
    } else {
        "That folder was not on the list.".into()
    })
}

pub fn list_allowed(data: &Path) -> String {
    let all = read_allowed(data);
    if all.is_empty() {
        return "No folders allowed. Claude cannot start runs until you run: spine --allow \"C:\\your\\project\"".into();
    }
    all.iter()
        .map(|a| {
            format!(
                "{}  ({}{})",
                a.root.display(),
                if a.any_command {
                    "any command"
                } else {
                    "profiles only"
                },
                a.worktrees.as_ref().map_or(String::new(), |w| format!(
                    "; worktrees inside {} run profiles only",
                    w.display()
                ))
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// ---- who may ask --------------------------------------------------------------------------------------------------

/// 32 random hex characters.  `RandomState` is seeded by the operating system for every use.
pub fn make_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    (0..2)
        .map(|_| {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u128(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos()),
            );
            h.write_u32(std::process::id());
            format!("{:016x}", h.finish())
        })
        .collect()
}

pub fn token_file(data: &Path) -> PathBuf {
    data.join("control.token")
}

/// Written when the monitor starts; whoever can read the user's data folder can use the control interface.
pub fn write_token(data: &Path) -> String {
    let token = make_token();
    let _ = std::fs::create_dir_all(data);
    let _ = std::fs::write(token_file(data), &token);
    token
}

pub fn read_token(data: &Path) -> String {
    std::fs::read_to_string(token_file(data))
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// Same length of work whatever the text, so the token cannot be found out letter by letter.
pub fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        diff |= usize::from(a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(1));
    }
    diff == 0
}

// ---- what Spine started ------------------------------------------------------------------------------------------

/// One run Spine started: its number (16 hex digits, also the end of its log's name), its wrapper process, and what it was.
#[derive(Clone, Debug, Default)]
pub struct Started {
    pub id: String,
    pub pid: u32,
    /// When that process began, to tell it from a later process that reused the number.
    pub created: f64,
    /// A hash of folder and command: asking again for the same thing finds this one.
    pub key: u64,
    pub request: String,
    pub at: f64,
    pub window: bool,
    pub cancelled: bool,
    /// When a stop was asked for; 0 for never.  Noted before anything is ended: the wrapper writes "exit 130" while the
    /// stop is still going on, and that is not a failure.
    pub stop_at: f64,
}

impl Started {
    /// The end this run came to is the stop somebody asked for.  `ended`: when its command's result was written; a
    /// command that had failed before the stop has still failed.  A stop nobody finished (Spine itself ended in the
    /// middle of it) explains only what ends soon after, not a failure much later.
    pub fn ended_by_request(&self, ended: Option<f64>) -> bool {
        (self.cancelled || self.stop_at > 0.0)
            && ended.is_none_or(|e| {
                e + 0.05 >= self.stop_at && (self.cancelled || e < self.stop_at + STOPPING)
            })
    }

    /// Somebody asked for a stop and it is still going on.
    pub fn stopping(&self, now: f64) -> bool {
        !self.cancelled && self.stop_at > 0.0 && now < self.stop_at + STOPPING
    }
}

/// Longer than a stop can take: nine seconds of asking, then ending what is left.
const STOPPING: f64 = 30.0;

pub fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The same folder (any spelling of it) and the same command are the same request.
pub fn request_key(folder: &Path, what: &str) -> u64 {
    fnv(&format!(
        "{}|{what}",
        folder.to_string_lossy().to_lowercase()
    ))
}

pub enum Stop {
    /// Nothing to end: this is the answer.
    Said(&'static str),
    /// A process to end: only the one that is still the same process.
    End(Started),
}

/// Ends a started run's process tree and waits a moment for it to be gone.  Only a process Spine itself started, and
/// only while it is still that process: a number that has since been reused is left alone.
pub fn end_and_check(entry: &Started, now: f64) -> bool {
    // The family is written down first: once the wrapper has ended on its own, nothing else could name it.
    let before = family(entry.pid);
    ask_politely(entry, now);
    if alive(entry, now) {
        end_tree(entry.pid);
    } else {
        sweep(entry.pid, &before);
    }
    for _ in 0..20 {
        if !alive(entry, now) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    !alive(entry, now)
}

/// Stop, first as a request: the wrapper is sent Ctrl+Break, passes it to the command, and gives it a few seconds to
/// clean up before it ends it itself (check.py).  Returns once the wrapper is gone or nine seconds have passed; what
/// is left is then ended by force, as it always was.
fn ask_politely(entry: &Started, now: f64) {
    if !alive(entry, now) || entry.pid == 0 {
        return;
    }
    let Ok(me) = std::env::current_exe() else {
        return;
    };
    let sent = Command::new(me)
        .arg("--break")
        .arg(entry.pid.to_string())
        .creation_flags(NO_WINDOW)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !sent {
        return;
    }
    // The wrapper gives the command three seconds, then ends it and writes its result: wait for all of that.
    for _ in 0..90 {
        if !alive(entry, now) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Sends Ctrl+Break to the process group `pid` leads, which shares this process's console only for a moment: it
/// attaches to the console of `pid`, sends, and lets go.  Run as `spine --break PID`, in a process of its own, so the
/// monitor never has a console of its own to lose.
pub fn send_break(pid: u32) -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn FreeConsole() -> i32;
        fn AttachConsole(pid: u32) -> i32;
        fn SetConsoleCtrlHandler(handler: usize, add: i32) -> i32;
        fn GenerateConsoleCtrlEvent(event: u32, group: u32) -> i32;
    }
    // SAFETY: plain calls with numbers only; CTRL_BREAK_EVENT is 1, and a null handler makes this process ignore Ctrl+C.
    unsafe {
        FreeConsole();
        if AttachConsole(pid) == 0 {
            return false;
        }
        SetConsoleCtrlHandler(0, 1);
        let sent = GenerateConsoleCtrlEvent(1, pid) != 0;
        std::thread::sleep(Duration::from_millis(150));
        FreeConsole();
        sent
    }
}

pub enum Reserved {
    Existing(String),
    Refused(&'static str),
    New(String),
}

#[derive(Default)]
pub struct Control {
    data: PathBuf,
    pub table: Vec<Started>,
    /// Names Claude gave a run's window and banner, by run id.
    pub labels: HashMap<String, String>,
    recent: Vec<f64>,
}

fn alive(entry: &Started, now: f64) -> bool {
    if entry.pid == 0 {
        return now - entry.at < STARTING;
    }
    // A negative start time says the process had already ended when it was noted: its number may belong to another now.
    entry.created > 0.0
        && Process::query(entry.pid)
            .is_some_and(|p| p.alive() && (p.usage().created - entry.created).abs() < 3.0)
}

/// The wrapper of a started run is still there: a slow start (a big repository) is not a lost one.
pub fn wrapper_alive(entry: &Started) -> bool {
    entry.pid != 0 && alive(entry, monitor_core::text::now())
}

fn new_id() -> String {
    make_token()[..16].to_string()
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit()) && id == id.to_lowercase()
}

impl Control {
    pub fn load(data: &Path) -> Self {
        let table = read_text(&data.join("started.json"))
            .and_then(|t| serde_json::from_str::<Vec<Value>>(&t).ok())
            .unwrap_or_default()
            .iter()
            .filter_map(|e| {
                Some(Started {
                    id: e["id"].as_str().filter(|i| valid_id(i))?.to_string(),
                    pid: e["pid"].as_u64()? as u32,
                    created: e["created"].as_f64().unwrap_or(0.0),
                    key: e["key"].as_u64().unwrap_or(0),
                    request: e["request"].as_str().unwrap_or("").to_string(),
                    at: e["at"].as_f64().unwrap_or(0.0),
                    window: e["window"].as_bool().unwrap_or(false),
                    cancelled: e["cancelled"].as_bool().unwrap_or(false),
                    stop_at: e["stop_at"].as_f64().unwrap_or(0.0),
                })
            })
            .collect();
        Control {
            data: data.to_path_buf(),
            table,
            ..Default::default()
        }
    }

    fn save(&self) {
        let list: Vec<Value> = self
            .table
            .iter()
            .map(|s| {
                json!({"id": s.id, "pid": s.pid, "created": s.created, "key": s.key, "request": s.request,
                       "at": s.at, "window": s.window, "cancelled": s.cancelled, "stop_at": s.stop_at})
            })
            .collect();
        let _ = std::fs::create_dir_all(&self.data);
        // Whole or not at all: a crash in the middle of saving must not leave a list that cannot be read, because the
        // request ids in it are what stop a retried start from running a command twice.
        let side = self.data.join("started.json.new");
        if std::fs::write(&side, json!(list).to_string()).is_ok() {
            let _ = std::fs::rename(&side, self.data.join("started.json"));
        }
    }

    /// Whether the run's log folder holds a file for it (`.log` once it began, `.done` once its command ended).
    fn has_run_file(&self, id: &str, ending: &str) -> bool {
        let tail = format!("-{id}{ending}");
        std::fs::read_dir(self.data.join("runs"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().ends_with(&tail))
    }

    /// The window that was asked for has been opened (or never could be).
    pub fn window_done(&mut self, id: &str) {
        if let Some(s) = self.table.iter_mut().find(|s| s.id == id) {
            s.window = false;
        }
        self.save();
    }

    pub fn entry(&self, id: &str) -> Option<&Started> {
        self.table.iter().find(|s| s.id == id)
    }

    pub fn live(&self, now: f64) -> Vec<&Started> {
        self.table
            .iter()
            .filter(|s| !s.cancelled && alive(s, now))
            .collect()
    }

    /// Decides at once whether a request may start, and notes it so a second identical one finds it.
    pub fn reserve(&mut self, key: u64, request: &str, window: bool, now: f64) -> Reserved {
        // A request id is remembered for an hour, also after its run ended: asking again after a lost reply gives back
        // that run, never a second one.  The same id for a different request is refused, and a new id is a rerun on
        // purpose.  (Kept in the saved list, so it also survives a restart of Spine; the list is capped.)
        if !request.is_empty() {
            let found = self
                .table
                .iter()
                .find(|s| s.request == request && now - s.at < REMEMBER_REQUEST)
                .cloned();
            if let Some(old) = found {
                // A start that never became a run (its wrapper is gone and it never wrote a log) must not pin the id: the
                // retry it invites would be told "lost" for an hour.  Nothing was started, so nothing is forgotten.
                let never = !alive(&old, now)
                    && now - old.at > STARTING + 10.0
                    && !self.has_run_file(&old.id, ".log");
                if never {
                    self.table.retain(|s| s.id != old.id);
                } else {
                    return if old.key == key {
                        Reserved::Existing(old.id.clone())
                    } else {
                        Reserved::Refused("request_id_reused")
                    };
                }
            }
        }
        // The same thing still going is not a second run, whatever the request id.  One whose command has ended but whose
        // wrapper is still finishing up is over: a new id for it is a rerun on purpose.
        let same = |s: &&Started| {
            !s.cancelled && alive(s, now) && s.key == key && !self.has_run_file(&s.id, ".done")
        };
        if let Some(found) = self.table.iter().find(same) {
            return Reserved::Existing(found.id.clone());
        }
        self.recent.retain(|t| now - t < 60.0);
        if self.live(now).len() >= MOST_LIVE {
            return Reserved::Refused("too_many_runs");
        }
        if self.recent.len() >= MOST_PER_MINUTE {
            return Reserved::Refused("too_fast");
        }
        self.recent.push(now);
        let id = new_id();
        self.table.push(Started {
            id: id.clone(),
            key,
            request: request.to_string(),
            at: now,
            window,
            ..Default::default()
        });
        // A run that is still going is never forgotten, and neither is a request id still within its hour; the oldest
        // finished ones beyond that go first.
        self.table
            .retain(|s| alive(s, now) || now - s.at < REMEMBER_REQUEST);
        while self.table.len() > 200 {
            match self.table.iter().position(|s| !alive(s, now)) {
                Some(at) => self.table.remove(at),
                None => break,
            };
        }
        // Saved before anything is launched, so a crash right after still knows this request.
        self.save();
        Reserved::New(id)
    }

    /// Notes the wrapper's process.  True when a stop was asked for while it was still starting: the caller ends it.
    pub fn commit(&mut self, id: &str, pid: u32) -> bool {
        let created = Process::query(pid)
            .filter(Process::alive)
            .map_or(-1.0, |p| p.usage().created);
        if let Some(s) = self.table.iter_mut().find(|s| s.id == id) {
            s.pid = pid;
            s.created = created;
        }
        self.save();
        self.table.iter().any(|s| s.id == id && s.cancelled)
    }

    /// The start did not happen: forget it, and let it not count against the rate.
    pub fn forget(&mut self, id: &str) {
        self.table.retain(|s| s.id != id);
        self.recent.pop();
        self.save();
    }

    /// First half of stopping: decides, under the lock, what there is to end.  Nothing slow happens here.
    pub fn begin_stop(&mut self, id: &str, now: f64) -> Stop {
        let Some(at) = self.table.iter().position(|s| s.id == id) else {
            return Stop::Said("unknown");
        };
        let entry = self.table[at].clone();
        if entry.cancelled {
            return Stop::Said("not_running");
        }
        if entry.pid == 0 {
            // Still being started: it is ended the moment its process is known (see `commit`).
            if !alive(&entry, now) {
                return Stop::Said("not_running");
            }
            self.table[at].cancelled = true;
            self.table[at].stop_at = now;
            self.save();
            return Stop::Said("stopped");
        }
        if !alive(&entry, now) {
            return Stop::Said("not_running");
        }
        self.table[at].stop_at = now;
        self.save();
        Stop::End(entry)
    }

    /// Second half, after the process was ended outside the lock: only a run that is really gone counts as stopped.
    pub fn finish_stop(&mut self, id: &str, gone: bool) -> &'static str {
        if !gone {
            if let Some(s) = self.table.iter_mut().find(|s| s.id == id) {
                s.stop_at = 0.0;
            }
            self.save();
            return "still_running";
        }
        if let Some(s) = self.table.iter_mut().find(|s| s.id == id) {
            s.cancelled = true;
        }
        self.save();
        "stopped"
    }

    /// Ends the run's wrapper and everything it started, all in one go (for callers that hold no lock that matters).
    #[cfg(test)]
    pub fn stop(&mut self, id: &str, now: f64) -> &'static str {
        match self.begin_stop(id, now) {
            Stop::Said(said) => said,
            Stop::End(entry) => {
                let gone = end_and_check(&entry, now);
                self.finish_stop(id, gone)
            }
        }
    }

    /// Everything the connector shows about what Spine started, newest first.
    pub fn started_json(&self, now: f64) -> Vec<Value> {
        self.table
            .iter()
            .rev()
            .take(12)
            .map(|s| json!({"run": s.id, "alive": !s.cancelled && alive(s, now), "cancelled": s.cancelled}))
            .collect()
    }
}

// ---- one request, from checking to started -------------------------------------------------------------------------

fn refuse(why: &str) -> Value {
    json!({"ok": false, "error": why})
}

/// `POST /run/start`: checks the folder and the command, starts the run apart from Spine, and answers at once.
pub fn start_run(shared: &Shared, port: u16, p: &HashMap<String, String>) -> Value {
    let text = |k: &str| p.get(k).map_or("", String::as_str);
    let data = shared.lock().paths.data.clone();
    let folder = match canonical_folder(text("folder")) {
        Ok(f) => f,
        Err(why) => return refuse(why),
    };
    let profile = Some(text("profile")).filter(|n| !n.is_empty());
    let argv = if text("argv").is_empty() {
        None
    } else {
        match serde_json::from_str::<Value>(text("argv"))
            .ok()
            .and_then(|v| valid_argv(&v))
        {
            Some(list) => Some(list),
            None => return refuse("bad_command"),
        }
    };
    if profile.is_some() == argv.is_some() {
        return refuse("give_a_profile_or_a_command");
    }
    if profile.is_some_and(|n| !valid_profile(n)) {
        return refuse("bad_profile");
    }
    let access = match authorize_run(&read_allowed(&data), &folder, argv.is_some()) {
        Ok(access) => access,
        Err(why) => return refuse(why),
    };
    let what = profile.map_or_else(
        || {
            format!(
                "argv:{}",
                argv.iter()
                    .flatten()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\u{1f}")
            )
        },
        |n| format!("profile:{n}"),
    );
    let key = request_key(&folder, &what);
    let window = text("window") != "0";
    let request: String = text("request")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c))
        .take(64)
        .collect();
    let reserved = shared
        .lock()
        .control
        .reserve(key, &request, window, monitor_core::text::now());
    let id = match reserved {
        Reserved::Existing(id) => {
            let mut monitor = shared.lock();
            let mut said = monitor.run_brief(&id);
            said["ok"] = json!(true);
            said["already"] = json!(true);
            // So a stable request id that gives back an old result is seen for what it is.
            if let Some(s) = monitor.control.entry(&id) {
                said["age_seconds"] = json!((monitor_core::text::now() - s.at).max(0.0).round());
            }
            return said;
        }
        Reserved::Refused(why) => return refuse(why),
        Reserved::New(id) => id,
    };
    let title = plain_title(text("title"), text("job"));
    let session: String = text("session")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(80)
        .collect();
    let launched = launch(&Launch {
        data: &data,
        port,
        folder: &folder,
        id: &id,
        profile,
        argv: argv.as_deref().unwrap_or(&[]),
        title: &title,
        session: &session,
        project: access.project.as_deref(),
    });
    match launched {
        Ok(pid) => {
            let cancelled = {
                let mut monitor = shared.lock();
                let cancelled = monitor.control.commit(&id, pid);
                if !title.is_empty() {
                    monitor.control.labels.insert(id.clone(), title);
                }
                cancelled
            };
            if cancelled {
                // A stop arrived while it was starting.
                end_tree(pid);
                shared.push();
                return json!({"ok": true, "run": id, "state": "cancelled"});
            }
            shared.push();
            json!({"ok": true, "run": id, "state": "starting", "window": window})
        }
        Err(why) => {
            shared.lock().control.forget(&id);
            refuse(&why)
        }
    }
}

// ---- starting the wrapper ---------------------------------------------------------------------------------------

fn kill(pid: u32, with_children: bool) {
    let mut command = Command::new("taskkill");
    command.args(["/PID", &pid.to_string(), "/F"]);
    if with_children {
        command.arg("/T");
    }
    let _ = command
        .creation_flags(NO_WINDOW)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// When a process began, in seconds.  None when it cannot be asked (it has just ended).
fn began(pid: u32) -> Option<f64> {
    monitor_core::win::Process::query(pid).map(|p| p.usage().created)
}

/// `root` and everything under it, as (pid, program name).  A process counts as a child only when it began after
/// its parent: the parent number of a process can name one that ended long ago and was numbered again since.
fn family(root: u32) -> Vec<(u32, String)> {
    let all = monitor_core::win::processes();
    let mut found = vec![root];
    let mut i = 0;
    while i < found.len() {
        let at = found[i];
        let parent_began = began(at);
        let kids: Vec<u32> = all
            .iter()
            .filter(|p| p.1 == at && !found.contains(&p.0))
            .filter(|p| match (parent_began, began(p.0)) {
                (Some(parent), Some(child)) => child + 0.001 >= parent,
                _ => false,
            })
            .map(|p| p.0)
            .collect();
        found.extend(kids);
        i += 1;
    }
    all.into_iter()
        .filter(|p| found.contains(&p.0))
        .map(|p| (p.0, p.2))
        .collect()
}

/// Ends a process and what it started.  Children whose parent went first lose the link, so the family is written
/// down before anything is ended, and whatever of it is still there afterwards (the same program under the same
/// number) is ended too.
pub fn end_tree(root: u32) {
    let before = family(root);
    // One by one, never `/T`: that walks parent numbers alone and could end an unrelated process.
    kill(root, false);
    for (pid, _) in before.iter().filter(|p| p.0 != root) {
        kill(*pid, false);
    }
    sweep(0, &before);
}

/// Whatever of a written-down family is still there (the same program under the same number), ended too; the root is
/// never touched here, since its number may be someone else's by now.
fn sweep(root: u32, before: &[(u32, String)]) {
    let before: Vec<(u32, String)> = before.iter().filter(|p| p.0 != root).cloned().collect();
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(100));
        let now = monitor_core::win::processes();
        let left: Vec<u32> = before
            .iter()
            .filter(|(pid, name)| now.iter().any(|p| p.0 == *pid && p.2 == *name))
            .map(|(pid, _)| *pid)
            .collect();
        if left.is_empty() {
            return;
        }
        left.into_iter().for_each(|pid| kill(pid, false));
    }
}

/// Python for check.py.  In WindowsApps sits either the Microsoft Store's real Python or a stub that opens the Store:
/// only one that answers `--version` as Python counts.
pub fn find_python() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .flat_map(|dir| ["python.exe", "py.exe"].map(|n| dir.join(n)))
        .filter(|p| p.is_file())
        .find(|p| {
            !p.to_string_lossy().to_lowercase().contains("windowsapps") || answers_as_python(p)
        })
}

fn answers_as_python(program: &Path) -> bool {
    Command::new(program)
        .arg("--version")
        .creation_flags(NO_WINDOW)
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|o| o.status.success() && o.stdout.starts_with(b"Python"))
}

/// check.py: beside the program when installed, else two folders up from `target\release` (a build from source).
pub fn find_check() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("SPINE_CHECK")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
    {
        return Some(p);
    }
    let exe = std::env::current_exe().ok()?;
    let here = exe.parent()?;
    [
        here.join("check.py"),
        here.join("..").join("..").join("check.py"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

pub struct Launch<'a> {
    pub data: &'a Path,
    pub port: u16,
    pub folder: &'a Path,
    pub id: &'a str,
    /// A profile name, or a command as an argument list.
    pub profile: Option<&'a str>,
    pub argv: &'a [String],
    pub title: &'a str,
    /// The Claude session asking, so the run belongs to its task; none for a run of its own.
    pub session: &'a str,
    /// Set when the folder is a worktree of an approved project: the project whose trusted rules it may run.
    pub project: Option<&'a Path>,
}

/// Runs `check.py start`, which checks the profile is trusted, starts the real run apart from this process and says
/// so.  Returns the wrapper's process number, or the reason it could not start.
pub fn launch(l: &Launch) -> Result<u32, String> {
    let python = find_python().ok_or("python_not_found")?;
    let check = find_check().ok_or("check_py_not_found")?;
    let mut command = Command::new(python);
    command
        .arg(check)
        .arg("start")
        .arg("--in")
        .arg(l.folder)
        .args(["--id", l.id]);
    if !l.title.is_empty() {
        command.args(["--title", l.title]);
    }
    if let Some(project) = l.project {
        command.arg("--project").arg(project);
    }
    match l.profile {
        Some(name) => command.args(["--profile", name]),
        None => command.arg("--").args(l.argv),
    };
    let mut child = command
        .env("SPINE_DATA", l.data)
        .env("SPINE_PORT", l.port.to_string())
        .env("PYTHONIOENCODING", "utf-8")
        // This monitor may have been started by some other Claude session: its number is not this run's.
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .envs(
            Some(l.session)
                .filter(|s| !s.is_empty())
                .map(|s| ("CLAUDE_CODE_SESSION_ID", s)),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(NO_WINDOW)
        .spawn()
        .map_err(|_| "python_not_found".to_string())?;
    let mut out = child.stdout.take().ok_or("start_failed")?;
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        let _ = std::io::Read::read_to_string(&mut out, &mut text);
        let _ = send.send(text);
    });
    let Ok(text) = receive.recv_timeout(Duration::from_secs(8)) else {
        // The starter and anything it already started: a run nobody tracks must not be left going.
        end_tree(child.id());
        let _ = child.wait();
        return Err("start_timeout".into());
    };
    let _ = child.wait();
    let said: Value = text
        .lines()
        .rev()
        .find_map(|l| serde_json::from_str(l).ok())
        .unwrap_or_default();
    if said["ok"] == true {
        said["pid"]
            .as_u64()
            .map(|p| p as u32)
            .ok_or_else(|| "start_failed".to_string())
    } else {
        Err(said["error"]
            .as_str()
            .filter(|e| e.len() < 40 && e.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
            .unwrap_or("start_failed")
            .to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spine-control-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn uninstalling_forgets_the_token_and_the_allowed_folders_only() {
        let base = temp("forget");
        std::fs::write(token_file(&base), "secret").unwrap();
        std::fs::write(
            base.join("config.json"),
            r#"{"github_repo": "a/b", "allowed_folders": ["C:/proj", {"path": "C:/x", "any_command": true}]}"#,
        )
        .unwrap();
        forget_access(&base).unwrap();
        assert!(!token_file(&base).exists(), "the token is gone");
        assert!(
            read_allowed(&base).is_empty(),
            "nothing is allowed any more"
        );
        let config: Value =
            serde_json::from_str(&std::fs::read_to_string(base.join("config.json")).unwrap())
                .unwrap();
        assert_eq!(config["github_repo"], "a/b", "other settings stay");
        let kept = std::fs::read_to_string(base.join("config.json.bak")).unwrap_or_default();
        assert!(
            !kept.contains("C:/proj"),
            "the first-edit backup does not keep the list: {kept}"
        );
        // A config without the list is left byte for byte as it was.
        let plain = temp("forget-plain");
        let text = r#"{"port": 8770, "auto_update": false}"#;
        std::fs::write(plain.join("config.json"), text).unwrap();
        forget_access(&plain).unwrap();
        assert_eq!(
            std::fs::read_to_string(plain.join("config.json")).unwrap(),
            text
        );
        assert!(!plain.join("config.json.bak").exists());
        // No config at all, and no token: nothing to do, and no file made.
        let empty = temp("forget-empty");
        forget_access(&empty).unwrap();
        assert!(!empty.join("config.json").exists());
    }

    #[test]
    fn a_sibling_with_the_same_start_is_not_inside() {
        assert!(under(Path::new(r"C:\proj"), Path::new(r"C:\proj\sub\deep")));
        assert!(under(Path::new(r"C:\PROJ"), Path::new(r"c:\proj")));
        assert!(!under(Path::new(r"C:\proj"), Path::new(r"C:\proj-evil")));
        assert!(!under(Path::new(r"C:\proj"), Path::new(r"C:\other")));
        assert!(!under(Path::new(""), Path::new(r"C:\anything")));
    }

    #[test]
    fn only_allowed_folders_may_start_and_raw_commands_need_their_own_yes() {
        let base = temp("allow");
        let (ok, plain, other) = (base.join("ok"), base.join("ok-sibling"), base.join("other"));
        for d in [&ok, &plain, &other, &ok.join("sub")] {
            std::fs::create_dir_all(d).unwrap();
        }
        let list = vec![
            Allowed {
                root: ok.clone(),
                any_command: false,
                worktrees: None,
            },
            Allowed {
                root: plain.clone(),
                any_command: true,
                worktrees: None,
            },
        ];
        let canon = |p: &Path| canonical_folder(&p.to_string_lossy()).unwrap();
        assert_eq!(authorize(&list, &canon(&ok), false), Ok(()));
        assert_eq!(authorize(&list, &canon(&ok.join("sub")), false), Ok(()));
        assert_eq!(
            authorize(&list, &canon(&ok), true),
            Err("raw_command_not_allowed")
        );
        assert_eq!(authorize(&list, &canon(&plain), true), Ok(()));
        assert_eq!(
            authorize(&list, &canon(&other), false),
            Err("folder_not_allowed")
        );
        assert_eq!(
            authorize(&[], &canon(&ok), false),
            Err("folder_not_allowed")
        );
        // `..` is resolved before the check, so it cannot climb out.
        let climbing = format!("{}\\..\\other", ok.display());
        assert_eq!(
            authorize(&list, &canonical_folder(&climbing).unwrap(), false),
            Err("folder_not_allowed")
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn bad_folders_are_refused_before_anything_else() {
        for bad in [
            "",
            r"\\server\share\x",
            r"\\?\UNC\server\share",
            "relative\\dir",
            "C:\\a\u{0}b",
            "C:\\no\\such\\folder\\anywhere",
        ] {
            assert!(canonical_folder(bad).is_err(), "{bad:?}");
        }
        assert!(canonical_folder(&std::env::temp_dir().to_string_lossy()).is_ok());
    }

    #[test]
    fn a_junction_out_of_the_allowed_folder_does_not_lead_outside() {
        let base = temp("junction");
        let (inside, outside) = (base.join("inside"), base.join("outside"));
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let link = inside.join("escape");
        let made = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&outside)
            .creation_flags(NO_WINDOW)
            .output()
            .is_ok_and(|o| o.status.success());
        assert!(made, "mklink /J should work without rights");
        let list = vec![Allowed {
            root: inside.clone(),
            any_command: false,
            worktrees: None,
        }];
        let through = canonical_folder(&link.to_string_lossy()).unwrap();
        assert_eq!(authorize(&list, &through, false), Err("folder_not_allowed"));
        let _ = Command::new("cmd")
            .args(["/C", "rmdir"])
            .arg(&link)
            .creation_flags(NO_WINDOW)
            .status();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_worktree_kept_inside_its_project_still_runs_the_projects_trusted_rules() {
        // Some projects keep their worktrees in `.claude\worktrees` inside the project, so the project's folder covers them too.
        // They must still count as worktrees, or the project's trust never reaches them.
        let base = temp("nested-worktrees");
        let (project, parent) = (base.join("proj"), base.join("proj").join("trees"));
        std::fs::create_dir_all(&parent).unwrap();
        let git = |dir: &Path, args: &[&str]| {
            Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(args)
                .creation_flags(NO_WINDOW)
                .output()
                .is_ok_and(|o| o.status.success())
        };
        assert!(git(&project, &["init", "-q"]));
        std::fs::write(project.join("a.txt"), "x").unwrap();
        assert!(git(&project, &["add", "-A"]));
        assert!(git(&project, &["commit", "-qm", "x"]));
        let inside = parent.join("wt1");
        assert!(git(
            &project,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "b1",
                &inside.to_string_lossy()
            ]
        ));
        let data = temp("nested-worktrees-data");
        allow(
            &data,
            &project.to_string_lossy(),
            false,
            Some(&parent.to_string_lossy()),
        )
        .unwrap();
        let list = read_allowed(&data);
        let canon = |p: &Path| canonical_folder(&p.to_string_lossy()).unwrap();
        assert_eq!(
            authorize_run(&list, &canon(&inside), false)
                .unwrap()
                .project,
            Some(canon(&project)),
            "the worktree is named as one, so the project's trust reaches it"
        );
        assert_eq!(
            authorize_run(&list, &canon(&project), false)
                .unwrap()
                .project,
            None
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_work_folder_is_approved_once_for_a_project_and_never_covers_raw_commands() {
        let base = temp("worktrees");
        let (project, parent, away) = (base.join("proj"), base.join("trees"), base.join("away"));
        for d in [&project, &parent, &away] {
            std::fs::create_dir_all(d).unwrap();
        }
        let git = |dir: &Path, args: &[&str]| {
            Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(args)
                .creation_flags(NO_WINDOW)
                .output()
                .is_ok_and(|o| o.status.success())
        };
        assert!(git(&project, &["init", "-q"]));
        std::fs::write(project.join("a.txt"), "x").unwrap();
        assert!(git(&project, &["add", "-A"]));
        assert!(git(&project, &["commit", "-qm", "x"]));
        let (inside, outside) = (parent.join("wt1"), away.join("wt2"));
        assert!(git(
            &project,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "b1",
                &inside.to_string_lossy()
            ]
        ));
        assert!(git(
            &project,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "b2",
                &outside.to_string_lossy()
            ]
        ));
        // The approval is made from the command line, like the person does it, and read back.
        let data = temp("worktrees-data");
        let said = allow(
            &data,
            &project.to_string_lossy(),
            true,
            Some(&parent.to_string_lossy()),
        )
        .unwrap();
        assert!(said.contains("profiles only"), "{said}");
        assert!(list_allowed(&data).contains("worktrees inside"));
        assert!(
            allow(
                &data,
                &project.to_string_lossy(),
                false,
                Some(&base.to_string_lossy())
            )
            .is_err(),
            "a folder that holds the project is no work folder"
        );
        assert!(
            allow(
                &data,
                &away.to_string_lossy(),
                false,
                Some(&parent.to_string_lossy())
            )
            .is_err(),
            "only a git repository gets one"
        );
        let list = read_allowed(&data);
        assert_eq!(list.len(), 1);
        assert!(list[0].any_command && list[0].worktrees.is_some());
        // Allowing the project again, to change another setting, keeps its work folder.
        let said = allow(&data, &project.to_string_lossy(), true, None).unwrap();
        assert!(said.contains("kept"), "{said}");
        assert!(read_allowed(&data)[0].worktrees.is_some());
        let canon = |p: &Path| canonical_folder(&p.to_string_lossy()).unwrap();
        // The project itself, as before; a new worktree inside the work folder, profiles only.
        assert_eq!(
            authorize_run(&list, &canon(&project), true)
                .unwrap()
                .project,
            None
        );
        let got = authorize_run(&list, &canon(&inside), false).unwrap();
        assert_eq!(got.project, Some(canon(&project)));
        assert_eq!(
            authorize_run(&list, &canon(&inside), true),
            Err("raw_command_not_allowed"),
            "any-command is never inherited, though the project has it"
        );
        // A registered worktree elsewhere: approving its parent would fix it.  Anything else is simply not allowed.
        assert_eq!(
            authorize_run(&list, &canon(&outside), false),
            Err("worktree_not_approved")
        );
        assert_eq!(
            authorize_run(&list, &canon(&away), false),
            Err("folder_not_allowed")
        );
        // Inside the work folder but not a worktree of the project.
        std::fs::create_dir_all(parent.join("plain")).unwrap();
        assert_eq!(
            authorize_run(&list, &canon(&parent.join("plain")), false),
            Err("worktree_not_verified")
        );
        // Without the approval a worktree is not allowed, and approving the project alone does not cover it.
        let bare = vec![Allowed {
            root: project.clone(),
            any_command: false,
            worktrees: None,
        }];
        assert_eq!(
            authorize_run(&bare, &canon(&inside), false),
            Err("worktree_not_approved")
        );
        // Taking the project off the list takes the work folder with it.
        disallow(&data, &project.to_string_lossy()).unwrap();
        assert_eq!(
            authorize_run(&read_allowed(&data), &canon(&inside), false),
            Err("folder_not_allowed")
        );
        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_list_is_edited_by_command_line_and_keeps_other_settings() {
        let data = temp("config");
        let folder = temp("config-folder");
        std::fs::write(
            data.join("config.json"),
            r#"{"port": 8770, "hide_words": ["x"]}"#,
        )
        .unwrap();
        allow(&data, &folder.to_string_lossy(), false, None).unwrap();
        allow(&data, &folder.to_string_lossy(), true, None).unwrap(); // again: replaces, no duplicate
        let all = read_allowed(&data);
        assert_eq!(all.len(), 1);
        assert!(all[0].any_command);
        let config: Value =
            serde_json::from_str(&std::fs::read_to_string(data.join("config.json")).unwrap())
                .unwrap();
        assert_eq!(config["port"], 8770);
        assert_eq!(config["hide_words"][0], "x");
        assert!(disallow(&data, &folder.to_string_lossy())
            .unwrap()
            .starts_with("Removed"));
        assert!(read_allowed(&data).is_empty());
        assert!(disallow(&data, &folder.to_string_lossy())
            .unwrap()
            .contains("not on the list"));
        // A broken config is never overwritten.
        std::fs::write(data.join("config.json"), "{not json").unwrap();
        assert!(allow(&data, &folder.to_string_lossy(), false, None).is_err());
        assert_eq!(
            std::fs::read_to_string(data.join("config.json")).unwrap(),
            "{not json"
        );
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn names_commands_and_titles_are_checked() {
        assert!(valid_profile("full") && valid_profile("unit-tests_2.0"));
        assert!(
            !valid_profile("")
                && !valid_profile("a b")
                && !valid_profile("x;y")
                && !valid_profile(&"a".repeat(41))
        );
        assert_eq!(
            valid_argv(&json!(["cargo", "test"])),
            Some(vec!["cargo".into(), "test".into()])
        );
        for bad in [
            json!([]),
            json!("cargo test"),
            json!(["cargo", 1]),
            json!([""]),
            json!(["a\u{0}"]),
            Value::Null,
        ] {
            assert!(valid_argv(&bad).is_none(), "{bad}");
        }
        assert_eq!(
            plain_title("Fix Spine bugs", "Building Spine"),
            "Fix Spine bugs \u{b7} Building Spine"
        );
        assert_eq!(plain_title("", "Tests"), "Tests");
        assert_eq!(
            plain_title("--", "--profile x"),
            "profile x",
            "never starts with a dash"
        );
        assert_eq!(plain_title("A\r\nB\t", "  "), "A B");
        assert_eq!(plain_title(&"x".repeat(100), "y").chars().count(), 60);
    }

    #[test]
    fn asking_twice_is_one_run_and_the_caps_hold() {
        let data = temp("table");
        let mut control = Control::load(&data);
        let key = request_key(Path::new(r"C:\Proj"), "full");
        let Reserved::New(first) = control.reserve(key, "", true, 100.0) else {
            panic!("first")
        };
        // Still starting: the same request is the same run, however it is spelled.
        let same = request_key(Path::new(r"c:\proj"), "full");
        assert_eq!(same, key);
        assert!(
            matches!(control.reserve(same, "", true, 101.0), Reserved::Existing(id) if id == first)
        );
        assert!(matches!(
            control.reserve(1, "req", true, 101.0),
            Reserved::New(_)
        ));
        assert!(
            matches!(
                control.reserve(1, "req", true, 102.0),
                Reserved::Existing(_)
            ),
            "same request id"
        );
        assert!(matches!(
            control.reserve(3, "", true, 103.0),
            Reserved::New(_)
        ));
        assert!(matches!(
            control.reserve(4, "", true, 104.0),
            Reserved::Refused("too_many_runs")
        ));
        control.forget(&first);
        assert!(matches!(
            control.reserve(4, "", true, 105.0),
            Reserved::New(_)
        ));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_run_table_survives_a_restart_and_a_dead_process_is_not_stopped_again() {
        let data = temp("restart");
        let mut control = Control::load(&data);
        let Reserved::New(id) = control.reserve(7, "", false, 100.0) else {
            panic!()
        };
        control.commit(&id, 4_000_000); // no such process
        let again = Control::load(&data);
        assert_eq!(again.entry(&id).map(|s| s.pid), Some(4_000_000));
        let mut again = again;
        assert_eq!(again.stop(&id, 200.0), "not_running");
        assert_eq!(again.stop("0123456789abcdef", 200.0), "unknown");
        assert!(again.live(200.0).is_empty());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_process_started_here_is_ended_with_its_children_and_only_by_its_own_number() {
        let data = temp("kill");
        let mut control = Control::load(&data);
        let Reserved::New(id) = control.reserve(9, "", false, 100.0) else {
            panic!()
        };
        let mut child = Command::new("cmd")
            .args(["/C", "ping -n 30 127.0.0.1 > nul"])
            .creation_flags(NO_WINDOW)
            .spawn()
            .unwrap();
        control.commit(&id, child.id());
        let now = monitor_core::text::now();
        assert_eq!(control.live(now).len(), 1);
        assert_eq!(control.stop(&id, now), "stopped");
        assert!(child.try_wait().unwrap().is_some(), "the process is gone");
        assert_eq!(
            control.stop(&id, now),
            "not_running",
            "stopping twice is fine"
        );
        assert!(control.entry(&id).is_some_and(|s| s.cancelled));
        // A recorded number that now belongs to another process is not touched.
        let mut other = Command::new("cmd")
            .args(["/C", "ping -n 30 127.0.0.1 > nul"])
            .creation_flags(NO_WINDOW)
            .spawn()
            .unwrap();
        let Reserved::New(wrong) = control.reserve(10, "", false, now) else {
            panic!()
        };
        control.commit(&wrong, other.id());
        if let Some(s) = control.table.iter_mut().find(|s| s.id == wrong) {
            s.created -= 3600.0; // it says the process began an hour earlier than it did
        }
        assert_eq!(control.stop(&wrong, now), "not_running");
        assert!(other.try_wait().unwrap().is_none(), "left alone");
        let _ = other.kill();
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_stop_during_the_start_ends_the_run_the_moment_it_is_known() {
        let data = temp("early");
        let mut control = Control::load(&data);
        let Reserved::New(id) = control.reserve(5, "", false, 100.0) else {
            panic!()
        };
        assert!(matches!(
            control.begin_stop(&id, 101.0),
            Stop::Said("stopped")
        ));
        assert!(control.commit(&id, 4_000_001), "the caller must end it now");
        assert!(matches!(
            control.begin_stop(&id, 102.0),
            Stop::Said("not_running")
        ));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_run_that_will_not_end_is_not_called_stopped() {
        let data = temp("stubborn");
        let mut control = Control::load(&data);
        let Reserved::New(id) = control.reserve(6, "", false, 100.0) else {
            panic!()
        };
        let mut child = Command::new("cmd")
            .args(["/C", "ping -n 30 127.0.0.1 > nul"])
            .creation_flags(NO_WINDOW)
            .spawn()
            .unwrap();
        control.commit(&id, child.id());
        let now = monitor_core::text::now();
        assert!(matches!(control.begin_stop(&id, now), Stop::End(_)));
        // Known, and written down, before anything is ended.
        assert!(control.entry(&id).is_some_and(|s| s.stopping(now + 5.0)));
        let kept = Control::load(&data);
        let kept = kept.entry(&id).unwrap();
        assert!(kept.ended_by_request(Some(now + 5.0)));
        assert!(
            !kept.ended_by_request(Some(now + 3600.0)),
            "a later failure is a failure"
        );
        assert_eq!(control.finish_stop(&id, false), "still_running");
        assert!(!control
            .entry(&id)
            .unwrap()
            .ended_by_request(Some(now + 5.0)));
        assert!(
            !control.entry(&id).unwrap().cancelled,
            "still counted as going"
        );
        assert!(
            matches!(control.begin_stop(&id, now), Stop::End(_)),
            "and can be tried again"
        );
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_request_id_means_the_same_run_only_for_the_same_thing() {
        let data = temp("request");
        let mut control = Control::load(&data);
        let Reserved::New(first) = control.reserve(1, "build", false, 100.0) else {
            panic!()
        };
        assert!(
            matches!(control.reserve(1, "build", false, 101.0), Reserved::Existing(id) if id == first)
        );
        assert!(
            matches!(
                control.reserve(2, "build", false, 102.0),
                Reserved::Refused("request_id_reused")
            ),
            "the same id for another folder or command is refused"
        );
        assert!(
            matches!(control.reserve(2, "build2", false, 102.0), Reserved::New(_)),
            "a new id is a deliberate new start"
        );
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_repeated_start_after_a_lost_reply_gives_back_the_run_that_already_ended() {
        let data = temp("lost-reply");
        let mut control = Control::load(&data);
        let Reserved::New(first) = control.reserve(1, "tests", false, 100.0) else {
            panic!()
        };
        control.commit(&first, 4_000_000); // no such process: the run is over
        assert!(!alive(control.entry(&first).unwrap(), 200.0));
        // It began (it wrote its log) and ended.
        std::fs::create_dir_all(data.join("runs")).unwrap();
        std::fs::write(
            data.join("runs")
                .join(format!("check-20261222-000000-{first}.log")),
            "x",
        )
        .unwrap();
        std::fs::write(
            data.join("runs")
                .join(format!("check-20261222-000000-{first}.done")),
            "{}",
        )
        .unwrap();
        assert!(
            matches!(control.reserve(1, "tests", false, 200.0), Reserved::Existing(id) if id == first),
            "the run has ended, the reply was lost: the same request gives the original run"
        );
        // After Spine restarted, too: the table is read back.
        let mut again = Control::load(&data);
        assert!(
            matches!(again.reserve(1, "tests", false, 300.0), Reserved::Existing(id) if id == first)
        );
        // Without a request id, a finished run is not given back: that is a rerun.
        assert!(matches!(
            again.reserve(1, "", false, 301.0),
            Reserved::New(_)
        ));
        // An hour later the id is forgotten.
        assert!(matches!(
            again.reserve(1, "tests", false, 100.0 + REMEMBER_REQUEST + 1.0),
            Reserved::New(_)
        ));
        // A stopped run's id still gives that run back (a retry of the start is not a rerun).
        let Reserved::New(stopped) = again.reserve(5, "x", false, 400.0) else {
            panic!()
        };
        again.commit(&stopped, 4_000_000);
        std::fs::write(
            data.join("runs")
                .join(format!("check-20261222-000001-{stopped}.log")),
            "x",
        )
        .unwrap();
        again.finish_stop(&stopped, true);
        assert!(
            matches!(again.reserve(5, "x", false, 401.0), Reserved::Existing(id) if id == stopped)
        );
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_start_that_never_became_a_run_does_not_pin_its_request_id() {
        let data = temp("never-ran");
        let mut control = Control::load(&data);
        let Reserved::New(first) = control.reserve(1, "again", false, 100.0) else {
            panic!()
        };
        control.commit(&first, 4_000_000); // the wrapper died at once and wrote no log
        let Reserved::New(second) = control.reserve(1, "again", false, 200.0) else {
            panic!("the retry with the same id must start the run, not be told it is lost")
        };
        assert_ne!(first, second);
        assert!(
            control.entry(&first).is_none(),
            "the entry of the start that never was is gone"
        );
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_same_thing_still_going_is_one_run_whatever_the_request_id_but_one_that_ended_is_not() {
        let data = temp("same-going");
        let mut control = Control::load(&data);
        let Reserved::New(first) = control.reserve(7, "a", false, 100.0) else {
            panic!()
        };
        // Still starting (no process yet): a new id for the same thing is the same run.
        assert!(
            matches!(control.reserve(7, "b", false, 101.0), Reserved::Existing(id) if id == first)
        );
        // Its command has ended (its .done is written) though the wrapper lingers: a new id is a rerun.
        std::fs::create_dir_all(data.join("runs")).unwrap();
        std::fs::write(
            data.join("runs")
                .join(format!("check-20261222-000000-{first}.done")),
            "{}",
        )
        .unwrap();
        assert!(matches!(
            control.reserve(7, "c", false, 102.0),
            Reserved::New(_)
        ));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_saved_list_is_whole_and_a_request_is_saved_before_anything_starts() {
        let data = temp("saved");
        let mut control = Control::load(&data);
        let Reserved::New(id) = control.reserve(3, "keep", false, 100.0) else {
            panic!()
        };
        // Nothing was committed (a crash before the wrapper began): the request is still known after a restart.
        let again = Control::load(&data);
        assert!(again.entry(&id).is_some());
        assert!(
            !data.join("started.json.new").exists(),
            "no half-written side file is left"
        );
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_config_that_cannot_be_trusted_is_never_overwritten() {
        let data = temp("utf16");
        let folder = temp("utf16-folder");
        let text: Vec<u8> = std::iter::once(0xFEFF_u16)
            .chain(r#"{"port": 8770}"#.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect();
        std::fs::write(data.join("config.json"), &text).unwrap();
        assert!(allow(&data, &folder.to_string_lossy(), false, None).is_err());
        assert_eq!(
            std::fs::read(data.join("config.json")).unwrap(),
            text,
            "left as it was"
        );
        // A good one is kept as config.json.bak before the first change.
        std::fs::write(data.join("config.json"), r#"{"port": 8770}"#).unwrap();
        allow(&data, &folder.to_string_lossy(), false, None).unwrap();
        assert_eq!(
            std::fs::read_to_string(data.join("config.json.bak")).unwrap(),
            r#"{"port": 8770}"#
        );
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_token_is_long_different_every_time_and_compared_whole() {
        let (a, b) = (make_token(), make_token());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
        assert!(
            same(&a, &a) && !same(&a, &b) && !same(&a, "") && !same("", &a) && !same(&a, &a[..31])
        );
        let data = temp("token");
        let written = write_token(&data);
        assert_eq!(read_token(&data), written);
        let _ = std::fs::remove_dir_all(&data);
    }
}
