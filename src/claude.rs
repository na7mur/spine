// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.

//! Connects Claude Code to Spine (the MCP server, the skills and the status line), or removes them again.  Done here
//! and not by a script, so the installer never has to start a hidden shell.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// (folder under ~/.claude/skills, where it sits beside spine.exe)
const PARTS: [(&str, &str); 3] = [
    ("spine", "skill/spine"),
    ("spine-export", "skill/spine-export"),
    ("spine-indicator", "mod/spine-indicator"),
];

fn env(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).unwrap_or_default())
}

fn folders(at: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(at)
        .map(|d| d.filter_map(|e| e.ok()).map(|e| e.path()).collect())
        .unwrap_or_default()
}

/// Claude Code's program: on PATH, else the newest copy the desktop app keeps for itself.
fn claude() -> Option<PathBuf> {
    let on_path = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .flat_map(|dir| ["claude.exe", "claude.cmd"].map(|n| dir.join(n)))
        .find(|p| p.is_file());
    on_path.or_else(|| {
        let mut found: Vec<PathBuf> = folders(&env("LOCALAPPDATA").join("Claude-Data"))
            .iter()
            .flat_map(|d| folders(&d.join("claude-code")))
            .flat_map(|d| folders(&d))
            .chain(folders(&env("APPDATA").join("Claude").join("claude-code")))
            .map(|d| d.join("claude.exe"))
            .filter(|p| p.is_file())
            .collect();
        found.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
        found.pop()
    })
}

fn quiet(program: &Path, args: &[&std::ffi::OsStr]) -> bool {
    Command::new(program)
        .args(args)
        .creation_flags(0x0800_0000)
        .output()
        .is_ok_and(|o| o.status.success())
}

fn copy_folder(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for item in std::fs::read_dir(from)? {
        let item = item?;
        let target = to.join(item.file_name());
        if item.file_type()?.is_dir() {
            copy_folder(&item.path(), &target)?;
        } else {
            std::fs::copy(item.path(), target)?;
        }
    }
    Ok(())
}

/// Where the Claude desktop app keeps its local connectors.  Which one depends on how the app was installed.
fn desktop_configs() -> Vec<PathBuf> {
    let name = "claude_desktop_config.json";
    let local = env("LOCALAPPDATA");
    let mut found = vec![env("APPDATA").join("Claude")];
    found.extend(folders(&local.join("Claude-Data")));
    found.extend(
        folders(&local.join("Packages"))
            .into_iter()
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("Claude_"))
            })
            .map(|p| p.join("LocalCache").join("Roaming").join("Claude")),
    );
    found
        .into_iter()
        .filter(|d| d.is_dir())
        .map(|d| d.join(name))
        .collect()
}

/// Adds or removes the "spine" connector, leaving everything else in the file as it was.  A file that is not valid
/// JSON is never touched, and the first change keeps a copy beside it.  A file that exists but cannot be read (locked,
/// not UTF-8) is not an empty file: only a missing one is.  Removing leaves a "spine" entry that points somewhere other
/// than Spine's own program alone: the person put it there.
fn edit_config(file: &Path, entry: Option<&serde_json::Value>) -> bool {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(problem) if problem.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return false,
    };
    let had = text.trim_start_matches('\u{feff}').trim();
    let had = serde_json::from_str::<serde_json::Value>(had).ok();
    let trimmed = text.trim_start_matches('\u{feff}').trim();
    let Ok(mut config) =
        serde_json::from_str::<serde_json::Value>(if trimmed.is_empty() { "{}" } else { trimmed })
    else {
        return false;
    };
    let Some(root) = config.as_object_mut() else {
        return false;
    };
    match entry {
        Some(entry) => {
            let servers = root
                .entry("mcpServers")
                .or_insert_with(|| serde_json::json!({}));
            let Some(servers) = servers.as_object_mut() else {
                return false;
            };
            servers.insert("spine".into(), entry.clone());
        }
        None => {
            let servers = root.get_mut("mcpServers").and_then(|s| s.as_object_mut());
            let ours = servers
                .as_ref()
                .and_then(|s| s.get("spine"))
                .is_some_and(is_spines_entry);
            if !ours {
                return true; // nothing of ours there, or the person pointed the name elsewhere
            }
            if let Some(servers) = servers {
                servers.remove("spine");
            }
        }
    }
    // Every update connects again: a file that already says this is left alone.
    if had.as_ref() == Some(&config) {
        return true;
    }
    let backup = file.with_extension("json.spine-backup");
    if !text.is_empty() && !backup.exists() && std::fs::write(&backup, &text).is_err() {
        return false;
    }
    serde_json::to_string_pretty(&config).is_ok_and(|new| replace_whole(file, &new))
}

/// Written beside the file and then put in its place, so a power cut never leaves half of Claude's settings.  A file
/// that is a link, or a folder that takes no new file, is written in place as before.
fn replace_whole(file: &Path, text: &str) -> bool {
    use std::io::Write;
    let link = std::fs::symlink_metadata(file).is_ok_and(|m| m.file_type().is_symlink());
    if !link {
        let spare = file.with_extension("json.spine-new");
        let done = std::fs::File::create(&spare)
            .and_then(|mut f| {
                f.write_all(text.as_bytes())?;
                f.sync_all()
            })
            .is_ok()
            && put_in_place(&spare, file);
        if done {
            return true;
        }
        let _ = std::fs::remove_file(&spare);
    }
    std::fs::write(file, text).is_ok()
}

/// `spare` becomes `file`.  A plain rename would give it the spare's permissions; ReplaceFileW keeps those of the file.
fn put_in_place(spare: &Path, file: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn ReplaceFileW(
            replaced: *const u16,
            replacement: *const u16,
            backup: *const u16,
            flags: u32,
            exclude: *const u8,
            reserved: *const u8,
        ) -> i32;
    }
    if !file.exists() {
        return std::fs::rename(spare, file).is_ok();
    }
    let wide = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain([0]).collect() };
    let (to, from) = (wide(file), wide(spare));
    let none = std::ptr::null();
    // SAFETY: both names end with a zero and outlive the call; the other pointers may be null.
    unsafe { ReplaceFileW(to.as_ptr(), from.as_ptr(), std::ptr::null(), 0, none, none) != 0 }
}

/// A connector entry made by Spine: its own program started with `--mcp`.
fn is_spines_entry(entry: &serde_json::Value) -> bool {
    let program = entry["command"].as_str().map(Path::new);
    program
        .and_then(|p| p.file_name())
        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("spine.exe"))
        && entry["args"] == serde_json::json!(["--mcp"])
}

/// Ordinary chats in the desktop app, on any plan, can then ask Spine about builds.
fn desktop(app: &Path, remove: bool) -> bool {
    let entry = serde_json::json!({"command": app.join("spine.exe"), "args": ["--mcp"]});
    let mut ok = true;
    for file in desktop_configs() {
        ok &= edit_config(&file, Some(&entry).filter(|_| !remove));
    }
    ok
}

/// Made by Spine: its skill or plugin file carries the maker's notice.
fn ours(folder: &Path) -> bool {
    ["SKILL.md", ".claude-plugin/plugin.json"]
        .iter()
        .any(|f| std::fs::read_to_string(folder.join(f)).is_ok_and(|t| t.contains("Red CodeK")))
}

/// Claude Code already has the "spine" server, pointing at this program.
fn registered(file: &Path, server: &Path) -> bool {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .is_some_and(|c| {
            let spine = &c["mcpServers"]["spine"];
            spine["command"].as_str().map(Path::new) == Some(server)
                && spine["args"] == serde_json::json!(["--mcp"])
        })
}

/// Claude Code has no "spine" server, or one that is Spine's own program.  An unreadable file counts as ours to leave.
fn spine_entry_is_ours(file: &Path) -> bool {
    match std::fs::read_to_string(file) {
        Err(problem) => problem.kind() == std::io::ErrorKind::NotFound,
        Ok(text) => serde_json::from_str::<serde_json::Value>(&text).is_ok_and(|c| {
            let spine = &c["mcpServers"]["spine"];
            spine.is_null() || is_spines_entry(spine)
        }),
    }
}

/// `app` is Spine's install folder.  Returns false when something could not be done.
pub fn connect(app: &Path, remove: bool) -> bool {
    let marker = app.join("connected.txt");
    if remove && !marker.exists() {
        return true; // never connected: remove nothing
    }
    let connected_desktop = desktop(app, remove);
    let skills = env("USERPROFILE").join(".claude").join("skills");
    if !remove && !env("USERPROFILE").join(".claude").is_dir() {
        // No Claude Code here: the desktop connector is all there is to do.
        let _ = std::fs::write(&marker, "Claude desktop");
        return connected_desktop;
    }
    let server = app.join("spine.exe");
    // Registered already: removing and adding again would leave a moment with no connector.
    let there = !remove && registered(&env("USERPROFILE").join(".claude.json"), &server);
    let program = claude();
    // Disconnecting takes out only a "spine" entry that is ours, not one the person pointed somewhere else.
    let user_own = remove && !spine_entry_is_ours(&env("USERPROFILE").join(".claude.json"));
    if let Some(program) = program.as_ref().filter(|_| !there && !user_own) {
        let args = ["mcp", "remove", "--scope", "user", "spine"].map(std::ffi::OsStr::new);
        quiet(program, &args);
    }
    let mut ok = connected_desktop;
    for (name, source) in PARTS {
        let to = skills.join(name);
        if to.exists() && !ours(&to) {
            ok = false; // a folder of that name that Spine did not make is left alone
            continue;
        }
        let _ = std::fs::remove_dir_all(&to);
        if !remove {
            ok &= copy_folder(&app.join(source), &to).is_ok();
        }
    }
    if remove {
        let _ = std::fs::remove_file(marker);
        return ok;
    }
    let _ = std::fs::write(&marker, "Claude Code");
    let paths = format!(
        "{}\n{}\n",
        app.display(),
        env("LOCALAPPDATA").join("Spine").display()
    );
    ok &= std::fs::write(skills.join("spine-indicator").join("app.txt"), paths).is_ok();
    if there {
        return ok;
    }
    // Whatever went wrong above: the entry that was there has been taken out, so this one must go in.
    let added = program.is_some_and(|program| {
        let mut args: Vec<&std::ffi::OsStr> = ["mcp", "add", "--scope", "user", "spine", "--"]
            .map(std::ffi::OsStr::new)
            .to_vec();
        args.push(server.as_os_str());
        args.push(std::ffi::OsStr::new("--mcp"));
        quiet(&program, &args)
    });
    ok && added
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_a_settings_file_keeps_who_may_open_it_and_leaves_nothing_beside_it() {
        let folder = std::env::temp_dir().join(format!("spine-whole-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        assert!(std::fs::create_dir_all(&folder).is_ok());
        let file = folder.join("settings.json");
        assert!(replace_whole(&file, "one"), "a new file");
        let icacls = |more: &[&str]| {
            use std::os::windows::process::CommandExt;
            let out = std::process::Command::new("icacls")
                .arg(&file)
                .args(more)
                .creation_flags(0x0800_0000)
                .output();
            out.map(|o| o.stdout).unwrap_or_default()
        };
        let plain = icacls(&[]);
        icacls(&["/grant", "*S-1-1-0:(R)"]);
        let own = icacls(&[]);
        assert_ne!(plain, own);
        assert!(replace_whole(&file, "two"));
        assert_eq!(std::fs::read_to_string(&file).ok().as_deref(), Some("two"));
        assert!(icacls(&[]) == own, "its permissions changed");
        assert_eq!(
            std::fs::read_dir(&folder).map(Iterator::count).ok(),
            Some(1)
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_connector_is_added_and_removed_without_touching_the_rest() {
        let dir = std::env::temp_dir().join(format!("spine-config-{}", std::process::id()));
        assert!(std::fs::create_dir_all(&dir).is_ok());
        let file = dir.join("claude_desktop_config.json");
        let read = || {
            serde_json::from_str::<serde_json::Value>(
                &std::fs::read_to_string(&file).unwrap_or_default(),
            )
        };
        assert!(std::fs::write(
            &file,
            r#"{"preferences":{"a":1},"mcpServers":{"other":{"command":"x"}}}"#
        )
        .is_ok());
        assert!(edit_config(
            &file,
            Some(&serde_json::json!({"command": "C:/x/spine.exe", "args": ["--mcp"]}))
        ));
        let added = read().unwrap_or_default();
        assert_eq!(added["mcpServers"]["spine"]["command"], "C:/x/spine.exe");
        assert_eq!(added["preferences"]["a"], 1);
        // Connecting again with the same entry writes nothing.
        let packed = serde_json::to_string(&added).unwrap_or_default();
        assert!(std::fs::write(&file, &packed).is_ok());
        assert!(edit_config(
            &file,
            Some(&serde_json::json!({"command": "C:/x/spine.exe", "args": ["--mcp"]}))
        ));
        assert_eq!(std::fs::read_to_string(&file).unwrap_or_default(), packed);
        let server = Path::new("x").join("spine.exe");
        let entry =
            serde_json::json!({"mcpServers": {"spine": {"command": &server, "args": ["--mcp"]}}});
        assert!(std::fs::write(&file, entry.to_string()).is_ok());
        assert!(registered(&file, &server));
        assert!(!registered(&file, Path::new("other")));
        assert!(std::fs::write(&file, &packed).is_ok());
        assert!(edit_config(&file, None));
        let removed = read().unwrap_or_default();
        assert!(removed["mcpServers"]["spine"].is_null());
        assert_eq!(removed["mcpServers"]["other"]["command"], "x");
        assert!(std::fs::write(&file, "not json").is_ok());
        assert!(!edit_config(&file, None));
        assert_eq!(
            std::fs::read_to_string(&file).unwrap_or_default(),
            "not json"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unreadable_config_is_left_alone_and_a_changed_connector_is_kept() {
        let dir = std::env::temp_dir().join(format!("spine-config2-{}", std::process::id()));
        assert!(std::fs::create_dir_all(&dir).is_ok());
        let file = dir.join("claude_desktop_config.json");
        let entry = serde_json::json!({"command": "C:/x/spine.exe", "args": ["--mcp"]});
        // A file that is not UTF-8 is not an empty file: it stays byte for byte, connecting or disconnecting.
        let odd: Vec<u8> = vec![0xff, 0xfe, b'{', 0, b'}', 0];
        assert!(std::fs::write(&file, &odd).is_ok());
        assert!(!edit_config(&file, Some(&entry)));
        assert!(!edit_config(&file, None));
        assert_eq!(std::fs::read(&file).unwrap_or_default(), odd);
        assert!(!dir.join("claude_desktop_config.json.spine-backup").exists());
        // A missing file is made.
        let _ = std::fs::remove_file(&file);
        assert!(edit_config(&file, Some(&entry)));
        assert!(std::fs::read_to_string(&file).is_ok_and(|t| t.contains("spine.exe")));
        // Disconnecting takes out Spine's own entry but keeps one the person pointed elsewhere.
        assert!(std::fs::write(
            &file,
            r#"{"mcpServers":{"spine":{"command":"node","args":["mine.js"]}}}"#
        )
        .is_ok());
        assert!(edit_config(&file, None));
        assert!(std::fs::read_to_string(&file).is_ok_and(|t| t.contains("mine.js")));
        assert!(spine_entry_is_ours(&dir.join("missing.json")));
        assert!(!spine_entry_is_ours(&file));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
