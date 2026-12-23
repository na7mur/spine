// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.

//! Work folders: one approval per project (`spine --allow PROJECT --worktrees PARENT`) lets named profiles run in any git
//! worktree of that project that sits inside PARENT, without asking again for each new one.  A folder counts only when
//! git itself says so, from both ends, and no link or junction is in the way:
//!
//! 1. it is inside PARENT (links, junctions and `..` are resolved first, so they cannot lead out);
//! 2. its own `.git` is a plain file (not a folder, not a link) that names a folder under the project's `.git\worktrees`;
//! 3. that folder says, in its `gitdir` file, that it belongs to this very `.git` file;
//! 4. the project's own `git worktree list` names the folder.
//!
//! Anything else is refused, and the refusal says why in a word.  A raw command is never run here, whatever the project
//! itself was allowed.

use crate::control::{canonical_folder, under};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const NO_WINDOW: u32 = 0x0800_0000;

/// A file or folder as it really is, without the `\\?\` that Windows puts in front of it.
fn real(path: &Path) -> Option<PathBuf> {
    let found = std::fs::canonicalize(path).ok()?;
    let text = found.to_string_lossy().into_owned();
    Some(PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text)))
}

fn same(a: &Path, b: &Path) -> bool {
    let key = |p: &Path| {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    key(a) == key(b)
}

/// Not a link of any kind: a junction, a symbolic link or a mount point would say the thing is somewhere else.
fn plain(path: &Path) -> Option<std::fs::Metadata> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    use std::os::windows::fs::MetadataExt;
    // FILE_ATTRIBUTE_REPARSE_POINT
    (meta.file_attributes() & 0x400 == 0).then_some(meta)
}

/// The first line of a small text file, if the file is small.
fn first_line(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > 4096 {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    Some(text.lines().next()?.trim().to_string())
}

/// The folder that holds `folder`'s own `.git` file, going up no further than just under `parent`.
fn worktree_root(parent: &Path, folder: &Path) -> Option<PathBuf> {
    let mut here = folder.to_path_buf();
    while under(parent, &here) && !same(parent, &here) {
        if std::fs::symlink_metadata(here.join(".git")).is_ok() {
            return Some(here);
        }
        here = here.parent()?.to_path_buf();
    }
    None
}

/// The folders `git worktree list` names for the project.
fn listed(project: &Path) -> Option<Vec<PathBuf>> {
    let done = Command::new("git")
        .arg("-C")
        .arg(project)
        .args(["worktree", "list", "--porcelain", "-z"])
        .creation_flags(NO_WINDOW)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !done.status.success() {
        return None;
    }
    Some(
        String::from_utf8_lossy(&done.stdout)
            // With -z the records are separated by NUL and a path is never quoted, whatever letters it has.
            .split('\0')
            .filter_map(|l| l.strip_prefix("worktree "))
            .filter_map(|p| real(Path::new(p)))
            .collect(),
    )
}

/// Whether `folder` (already canonical) is a worktree of `project` that sits inside `parent`.  Both of those are
/// canonical too.  `Err` carries the reason in words for the log and the tests; callers answer with one code.
pub fn verify(project: &Path, parent: &Path, folder: &Path) -> Result<PathBuf, &'static str> {
    if !under(parent, folder) || same(parent, folder) {
        return Err("outside the approved folder");
    }
    let root = worktree_root(parent, folder).ok_or("no worktree of its own here")?;
    let dot_git = root.join(".git");
    let meta = plain(&dot_git).ok_or("its .git is a link")?;
    if !meta.is_file() {
        return Err("its .git is not a file, so it is not a linked worktree");
    }
    // The project must be a repository of its own, not itself a linked worktree.
    let common = project.join(".git");
    if !plain(&common).is_some_and(|m| m.is_dir()) {
        return Err("the approved project is not a plain git repository");
    }
    let common = real(&common).ok_or("the project's .git cannot be read")?;
    let named = first_line(&dot_git)
        .and_then(|l| l.strip_prefix("gitdir:").map(|p| p.trim().to_string()))
        .ok_or("its .git does not name a git folder")?;
    let named = if Path::new(&named).is_absolute() {
        PathBuf::from(&named)
    } else {
        root.join(&named)
    };
    let entry = real(&named).ok_or("the git folder it names is not there")?;
    // The entry lives in the project's own .git\worktrees, directly.
    let inside = entry
        .parent()
        .is_some_and(|p| same(p, &common.join("worktrees")));
    if !inside {
        return Err("it belongs to another repository");
    }
    // And the entry says the same thing back: a copied .git file leads here, but the entry would name the original.
    let back =
        first_line(&entry.join("gitdir")).ok_or("the project does not know this worktree")?;
    // Git may write this link relative to its own folder.
    let back = if Path::new(&back).is_absolute() {
        PathBuf::from(&back)
    } else {
        entry.join(&back)
    };
    if !real(&back).is_some_and(|b| same(&b, &real(&dot_git).unwrap_or_default())) {
        return Err("the project names another place for it");
    }
    // The project's own `git worktree list` names it, too.
    let list = listed(project).ok_or("git could not list the project's worktrees")?;
    if !list.iter().any(|p| same(p, &root)) {
        return Err("git does not list it as a worktree of the project");
    }
    Ok(root)
}

/// Whether `folder` is a git worktree of `project` wherever it is (only files are read): used to tell a refusal that a
/// one-time approval of its parent folder would fix from one that nothing would.
pub fn belongs_to(project: &Path, folder: &Path) -> bool {
    let mut here = folder.to_path_buf();
    loop {
        let dot_git = here.join(".git");
        if plain(&dot_git).is_some_and(|m| m.is_file()) {
            let Some(line) = first_line(&dot_git)
                .and_then(|l| l.strip_prefix("gitdir:").map(|p| p.trim().to_string()))
            else {
                return false;
            };
            let named = if Path::new(&line).is_absolute() {
                PathBuf::from(line)
            } else {
                here.join(line)
            };
            return real(&named)
                .and_then(|e| e.parent().map(Path::to_path_buf))
                .zip(real(&project.join(".git")))
                .is_some_and(|(p, common)| same(&p, &common.join("worktrees")));
        }
        match here.parent() {
            Some(up) if up != here => here = up.to_path_buf(),
            _ => return false,
        }
    }
}

/// For a folder inside a git worktree: the worktree's own folder and the project it belongs to (only files are read).
pub fn worktree_of(folder: &Path) -> Option<(PathBuf, PathBuf)> {
    let mut here = folder.to_path_buf();
    loop {
        let dot_git = here.join(".git");
        if plain(&dot_git).is_some_and(|m| m.is_file()) {
            let line = first_line(&dot_git)?
                .strip_prefix("gitdir:")?
                .trim()
                .to_string();
            let named = if Path::new(&line).is_absolute() {
                PathBuf::from(line)
            } else {
                here.join(line)
            };
            // <project>\.git\worktrees\<name>
            let common = real(&named)?.parent()?.parent()?.to_path_buf();
            let project = (common.file_name()? == ".git")
                .then(|| common.parent().map(Path::to_path_buf))??;
            return Some((here, project));
        }
        match here.parent() {
            Some(up) if up != here => here = up.to_path_buf(),
            _ => return None,
        }
    }
}

/// The exact command the person types once (in PowerShell) so a run may start in `folder`, or None when none would do:
/// a worktree of a project gets `--allow` for the project and `--worktrees` for the folder it sits in; any other folder
/// is allowed as it is.  A path under the user's profile is written with `$env:USERPROFILE`, so the user's name is not in
/// the text and the command still works.
pub fn allow_command(folder: &Path, profile: Option<&Path>) -> Option<String> {
    let quote = |path: &Path| -> Option<String> {
        let text = path.to_string_lossy().into_owned();
        if text
            .chars()
            .any(|c| matches!(c, '$' | '`' | '"' | '\'' | '\n' | '\r'))
        {
            return None;
        }
        if let Some(rest) = profile.and_then(|p| {
            let p = p.to_string_lossy().trim_end_matches('\\').to_string();
            // Compared byte for byte (ASCII case ignored), so a name with other letters cannot shift the cut.
            let head_ok = text.len() > p.len()
                && text.is_char_boundary(p.len())
                && text[..p.len()].eq_ignore_ascii_case(&p)
                && text[p.len()..].starts_with('\\');
            head_ok.then(|| text[p.len()..].to_string())
        }) {
            return Some(format!("\"$env:USERPROFILE{rest}\""));
        }
        Some(format!("\"{text}\""))
    };
    match worktree_of(folder) {
        Some((tree, project)) => {
            let parent = parent_for(&project, &tree.parent()?.to_string_lossy()).ok()?;
            Some(format!(
                "spine --allow {} --worktrees {}",
                quote(&project)?,
                quote(&parent)?
            ))
        }
        None => Some(format!("spine --allow {}", quote(folder)?)),
    }
}

/// The parent folder the person names with `--worktrees`: a real local folder that is not a drive root, not the project
/// and not a folder that holds the project (a "worktree folder" has to be a place of its own).
pub fn parent_for(project: &Path, raw: &str) -> Result<PathBuf, String> {
    let parent =
        canonical_folder(raw).map_err(|e| format!("Not an existing local folder ({e})."))?;
    if parent.parent().is_none() || parent.components().count() <= 2 {
        return Err("That is a whole drive. Name a folder of its own for the worktrees.".into());
    }
    if same(&parent, project) {
        return Err(
            "That is the project itself. Name the folder that will hold its worktrees.".into(),
        );
    }
    if under(&parent, project) {
        return Err(
            "That folder holds the project. Name a folder of its own for the worktrees.".into(),
        );
    }
    Ok(parent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_allow_command_names_the_project_and_the_folder_the_worktree_sits_in() {
        // A worktree of a project: --allow for the project, --worktrees for the folder the worktree is in.
        let base = std::env::temp_dir().join(format!("spine-allow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let project = base.join("proj");
        let trees = base.join("trees");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&trees).unwrap();
        let ok = |args: &[&str], dir: &Path| {
            Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(args)
                .creation_flags(NO_WINDOW)
                .output()
                .is_ok_and(|o| o.status.success())
        };
        if !(ok(&["init", "-q"], &project)
            && ok(&["commit", "-q", "--allow-empty", "-m", "x"], &project)
            && ok(
                &["worktree", "add", "-q", trees.join("wt").to_str().unwrap()],
                &project,
            ))
        {
            return; // no git here: nothing to test
        }
        let wt = real(&trees.join("wt")).unwrap();
        let inside = wt.join("src");
        std::fs::create_dir_all(&inside).unwrap();
        let said = allow_command(&inside, None).unwrap();
        let (p, t) = (real(&project).unwrap(), real(&trees).unwrap());
        assert_eq!(
            said,
            format!(
                "spine --allow \"{}\" --worktrees \"{}\"",
                p.display(),
                t.display()
            )
        );
        // a plain folder is allowed as it is, and a profile path is spelled with the variable
        let profile = real(&base).unwrap();
        assert_eq!(
            allow_command(&p, Some(&profile)).unwrap_or_default(),
            format!("spine --allow \"{}\"", p.display())
                .replace(&profile.display().to_string(), "$env:USERPROFILE")
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    fn git(dir: &Path, args: &[&str]) -> bool {
        Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(args)
            .creation_flags(NO_WINDOW)
            .output()
            .is_ok_and(|o| o.status.success())
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spine-wt-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        real(&dir).unwrap()
    }

    fn junction(link: &Path, target: &Path) {
        assert!(Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .creation_flags(NO_WINDOW)
            .output()
            .is_ok_and(|o| o.status.success()));
    }

    fn unjunction(link: &Path) {
        let _ = Command::new("cmd")
            .args(["/C", "rmdir"])
            .arg(link)
            .creation_flags(NO_WINDOW)
            .status();
    }

    #[test]
    fn only_a_real_worktree_of_the_project_inside_the_approved_folder_counts() {
        let base = temp("verify");
        let (project, parent, elsewhere) =
            (base.join("proj"), base.join("trees"), base.join("away"));
        for d in [&project, &parent, &elsewhere] {
            std::fs::create_dir_all(d).unwrap();
        }
        assert!(git(&project, &["init", "-q"]));
        std::fs::write(project.join("a.txt"), "x").unwrap();
        assert!(git(&project, &["add", "-A"]));
        assert!(git(&project, &["commit", "-qm", "x"]));
        let inside = parent.join("wt1");
        let outside = elsewhere.join("wt2");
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
        let parent_real = real(&parent).unwrap();

        // The good one, and a folder deeper inside it.
        std::fs::create_dir_all(inside.join("deeper")).unwrap();
        assert_eq!(
            verify(&project, &parent_real, &real(&inside).unwrap()).unwrap(),
            real(&inside).unwrap()
        );
        assert!(verify(
            &project,
            &parent_real,
            &real(&inside.join("deeper")).unwrap()
        )
        .is_ok());
        // A registered worktree outside the approved folder does not count, and the folder itself does not.
        assert!(verify(&project, &parent_real, &real(&outside).unwrap()).is_err());
        assert!(verify(&project, &parent_real, &parent_real).is_err());
        assert!(
            belongs_to(&project, &real(&outside).unwrap()),
            "it is the project's, so approving its parent would fix it"
        );
        assert!(!belongs_to(&project, &real(&elsewhere).unwrap()));
        // `..` is resolved before anything is compared.
        let climbing = format!("{}\\..\\..\\away\\wt2", inside.display());
        assert!(verify(
            &project,
            &parent_real,
            &canonical_folder(&climbing).unwrap()
        )
        .is_err());
        // A junction inside the approved folder that leads to the outside one leads outside.
        let link = parent.join("sneaky");
        junction(&link, &outside);
        assert!(verify(
            &project,
            &parent_real,
            &canonical_folder(&link.to_string_lossy()).unwrap()
        )
        .is_err());
        unjunction(&link);
        // A plain folder, a clone and a copy of the files are not worktrees.
        let plain_dir = parent.join("plain");
        std::fs::create_dir_all(&plain_dir).unwrap();
        assert!(verify(&project, &parent_real, &real(&plain_dir).unwrap()).is_err());
        let clone = parent.join("clone");
        assert!(Command::new("git")
            .args(["clone", "-q"])
            .arg(&project)
            .arg(&clone)
            .creation_flags(NO_WINDOW)
            .output()
            .is_ok_and(|o| o.status.success()));
        assert!(
            verify(&project, &parent_real, &real(&clone).unwrap()).is_err(),
            "a clone has its own .git folder"
        );
        // A worktree of another repository, sitting in the approved folder.
        let stranger = base.join("stranger");
        std::fs::create_dir_all(&stranger).unwrap();
        assert!(git(&stranger, &["init", "-q"]));
        std::fs::write(stranger.join("b.txt"), "y").unwrap();
        assert!(git(&stranger, &["add", "-A"]));
        assert!(git(&stranger, &["commit", "-qm", "y"]));
        let foreign = parent.join("foreign");
        assert!(git(
            &stranger,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "f1",
                &foreign.to_string_lossy()
            ]
        ));
        assert!(
            verify(&project, &parent_real, &real(&foreign).unwrap()).is_err(),
            "it belongs to another repository"
        );
        // A copy of a good worktree's .git file in a new folder leads to the real one, which names the real place.
        let copy = parent.join("copy");
        std::fs::create_dir_all(&copy).unwrap();
        std::fs::copy(inside.join(".git"), copy.join(".git")).unwrap();
        assert!(
            verify(&project, &parent_real, &real(&copy).unwrap()).is_err(),
            "the project names another place for it"
        );
        // A replaced folder: the worktree is deleted and a plain folder takes its place.
        std::fs::remove_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&inside).unwrap();
        assert!(verify(&project, &parent_real, &real(&inside).unwrap()).is_err());
        // The folder that may be named for approval.
        assert!(parent_for(&project, &parent.to_string_lossy()).is_ok());
        assert!(parent_for(&project, &project.to_string_lossy()).is_err());
        assert!(
            parent_for(&project, &base.to_string_lossy()).is_err(),
            "it holds the project"
        );
        assert!(parent_for(&project, "C:\\").is_err(), "a whole drive");
        let _ = std::fs::remove_dir_all(&base);
    }
}
