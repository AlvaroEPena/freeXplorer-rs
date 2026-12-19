//! Whether a folder can be mounted on, said before trying. Mounting makes the folder when it
//! isn't there, needs it to be empty, and needs the person to be allowed to use it; this finds out
//! the same things ahead of time, so what comes back is what to do about it and not the error
//! of whichever step failed first.

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::MountPointCheck;

/// The folder the text means. `~` is the person's home folder and a relative path is made
/// absolute. None for empty text and for `*`, which both mean the usual place.
pub fn resolve(text: &str) -> Option<PathBuf> {
    resolve_with(text, crate::posix::home_of_user())
}

fn resolve_with(text: &str, home: Option<PathBuf>) -> Option<PathBuf> {
    let text = text.trim();
    if text.is_empty() || text == "*" {
        return None;
    }
    let expanded = match &home {
        Some(home) if text == "~" => home.clone(),
        Some(home) if text.starts_with("~/") => home.join(&text[2..]),
        _ => PathBuf::from(text),
    };
    Some(std::path::absolute(&expanded).unwrap_or(expanded))
}

pub fn check(text: &str) -> Option<MountPointCheck> {
    let folder = resolve(text)?;
    // SAFETY: no arguments
    let is_root = unsafe { libc::geteuid() } == 0;
    Some(check_folder(&folder, is_root))
}

/// Can this user do these things with the folder?
fn allowed(path: &Path, mode: libc::c_int) -> bool {
    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: nul terminated path
    unsafe { libc::access(c_path.as_ptr(), mode) == 0 }
}

#[cfg(target_os = "linux")]
fn on_read_only_file_system(path: &Path) -> bool {
    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: nul terminated path, and a zeroed statvfs is a valid thing to hand over
    unsafe {
        let mut stats: libc::statvfs = std::mem::zeroed();
        libc::statvfs(c_path.as_ptr(), &mut stats) == 0 && (stats.f_flag & libc::ST_RDONLY) != 0
    }
}

#[cfg(not(target_os = "linux"))]
fn on_read_only_file_system(_path: &Path) -> bool {
    false
}

/// Whether this user is let use FUSE at all. Mounting opens /dev/fuse as the user who asks, so a
/// /dev/fuse that only root can open keeps everybody else from mounting anything, whatever
/// folder they pick. None when it's fine, or when there is nothing to say (root, or macOS).
pub fn fuse_access_problem() -> Option<String> {
    if cfg!(target_os = "macos") {
        return None;
    }
    // SAFETY: no arguments
    if unsafe { libc::geteuid() } == 0 {
        return None;
    }
    let device = Path::new("/dev/fuse");
    // a missing one is the driver check's to report
    let meta = std::fs::metadata(device).ok()?;
    if allowed(device, libc::R_OK | libc::W_OK) {
        return None;
    }
    Some(format!(
        "This user isn't allowed to use FUSE, so nothing can be mounted: /dev/fuse belongs to user id {} and group id {} with permissions {:o}. Start the program with sudo, or let your user use it (for example by joining the group that owns /dev/fuse, or with a udev rule that opens it).",
        meta.uid(),
        meta.gid(),
        meta.mode() & 0o7777
    ))
}

fn check_folder(folder: &Path, is_root: bool) -> MountPointCheck {
    let mut result = MountPointCheck {
        folder: folder.to_path_buf(),
        problem: None,
        notes: Vec::new(),
        will_create: false,
    };
    let shown = folder.display();
    let own_it = format!("Give yourself the folder with: sudo chown $USER {shown}, or start the program with sudo.");

    if folder.parent().is_none() {
        result.problem = Some("That's the root of the file system, pick a folder of its own.".into());
        return result;
    }

    match std::fs::metadata(folder) {
        Ok(meta) => {
            if !meta.is_dir() {
                result.problem = Some(format!("{shown} is a file, pick a folder."));
                return result;
            }
            // a mount has another device number than the folder it sits in
            let parent_device = folder.parent().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.dev());
            if parent_device.is_some_and(|dev| dev != meta.dev()) {
                result.problem = Some(format!(
                    "Something is already mounted on {shown}: an earlier mount or another drive. Unmount it first or pick another folder."
                ));
                return result;
            }
            match std::fs::read_dir(folder) {
                Ok(mut entries) => {
                    if entries.next().is_some() {
                        result.problem = Some(format!(
                            "{shown} isn't empty. Mount onto an empty folder, or onto one that doesn't exist yet."
                        ));
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                    result.problem = Some(format!("No permission to look inside {shown}. {own_it}"));
                }
                Err(e) => result.problem = Some(format!("Can't read {shown}: {e}")),
            }
            if result.problem.is_none() && !is_root && !allowed(folder, libc::W_OK | libc::X_OK) {
                result.problem = Some(format!("No permission to mount on {shown}. {own_it}"));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // it gets made, along with whatever is missing above it
            let Some(ancestor) = folder.ancestors().skip(1).find(|a| a.exists()) else {
                result.problem = Some(format!("Nothing of {shown} exists, so it can't be made."));
                return result;
            };
            if !ancestor.is_dir() {
                result.problem = Some(format!(
                    "{} is a file, so {shown} can't be made inside it.",
                    ancestor.display()
                ));
            } else if !is_root && !allowed(ancestor, libc::W_OK | libc::X_OK) {
                result.problem = Some(format!(
                    "No permission to make {shown}: {} isn't yours to write in. Make the folder first with: sudo mkdir -p {shown} && sudo chown $USER {shown}, or start the program with sudo.",
                    ancestor.display()
                ));
            } else if on_read_only_file_system(ancestor) {
                result.problem = Some(format!(
                    "{shown} can't be made: {} is on a read-only file system.",
                    ancestor.display()
                ));
            } else {
                result.will_create = true;
                result.notes.push(
                    "The folder doesn't exist yet. It's made when mounting and taken away again when unmounting."
                        .into(),
                );
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            result.problem = Some(format!(
                "No permission to get to {shown}: a folder above it can't be entered. {own_it}"
            ));
        }
        Err(e) => {
            // a file somewhere along the path makes every folder under it "not a directory"
            result.problem = Some(match folder.ancestors().skip(1).find(|a| a.is_file()) {
                Some(file) => format!("{} is a file, so {shown} can't be made inside it.", file.display()),
                None => format!("Can't use {shown}: {e}"),
            });
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn is_root() -> bool {
        // SAFETY: no arguments
        unsafe { libc::geteuid() == 0 }
    }

    #[test]
    fn empty_text_and_star_mean_the_usual_place() {
        for text in ["", "   ", "*", " * "] {
            assert!(resolve(text).is_none(), "{text:?}");
            assert!(check(text).is_none(), "{text:?}");
        }
    }

    #[test]
    fn home_and_relative_paths_are_made_absolute() {
        let home = Some(PathBuf::from("/home/someone"));
        assert_eq!(resolve_with("~", home.clone()).unwrap(), Path::new("/home/someone"));
        assert_eq!(
            resolve_with("~/mnt/xbox", home.clone()).unwrap(),
            Path::new("/home/someone/mnt/xbox")
        );
        assert_eq!(resolve_with("/mnt/xbox", home.clone()).unwrap(), Path::new("/mnt/xbox"));
        assert!(resolve_with("xbox", home.clone()).unwrap().is_absolute());
        // a ~ that isn't the start of the path is just a character
        assert_eq!(resolve_with("/mnt/~x", home).unwrap(), Path::new("/mnt/~x"));
    }

    #[test]
    fn an_empty_folder_is_fine() {
        let dir = tempfile::tempdir().unwrap();
        let result = check(dir.path().to_str().unwrap()).unwrap();
        assert!(result.problem.is_none(), "{:?}", result.problem);
        assert!(!result.will_create);
        assert!(result.notes.is_empty());
    }

    #[test]
    fn a_folder_with_things_in_it_is_refused_like_mounting_does() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("something.txt"), b"x").unwrap();
        let result = check(dir.path().to_str().unwrap()).unwrap();
        assert!(result.problem.unwrap().contains("isn't empty"));
    }

    #[test]
    fn a_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        assert!(
            check(file.to_str().unwrap())
                .unwrap()
                .problem
                .unwrap()
                .contains("is a file")
        );
        // and nothing can be made inside one
        let inside = file.join("sub");
        let problem = check(inside.to_str().unwrap()).unwrap().problem.unwrap();
        assert!(problem.contains("is a file"), "{problem}");
    }

    #[test]
    fn a_folder_that_isnt_there_is_made_when_it_can_be() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("a").join("b").join("xbox");
        let result = check(target.to_str().unwrap()).unwrap();
        assert!(result.problem.is_none(), "{:?}", result.problem);
        assert!(result.will_create);
        assert!(result.notes[0].contains("made when mounting"));
        // looking doesn't make anything
        assert!(!target.exists());
    }

    #[test]
    fn fuse_access_is_only_a_problem_when_dev_fuse_is_closed_to_this_user() {
        // SAFETY: no arguments
        let root = unsafe { libc::geteuid() } == 0;
        match fuse_access_problem() {
            None => {}
            Some(why) => {
                assert!(
                    !root && !cfg!(target_os = "macos"),
                    "root and macOS have nothing to say"
                );
                assert!(why.contains("/dev/fuse") && why.contains("sudo"), "{why}");
                assert!(!allowed(Path::new("/dev/fuse"), libc::R_OK | libc::W_OK));
            }
        }
        if root {
            assert!(fuse_access_problem().is_none());
        }
    }

    #[test]
    fn the_root_of_the_file_system_is_refused() {
        assert!(check("/").unwrap().problem.unwrap().contains("root"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn something_already_mounted_there_is_noticed() {
        // /proc is a mount of its own on every Linux
        let problem = check("/proc").unwrap().problem.unwrap();
        assert!(problem.contains("already mounted"), "{problem}");
    }

    #[test]
    fn someone_elses_folder_says_how_to_get_it() {
        if is_root() {
            return; // root can use anything, there is nothing to refuse
        }
        let dir = tempfile::tempdir().unwrap();
        let locked = dir.path().join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();

        // an existing folder that can't be written to
        let problem = check(locked.to_str().unwrap()).unwrap().problem.unwrap();
        assert!(
            problem.contains("No permission to mount") && problem.contains("chown"),
            "{problem}"
        );
        // and a new one that can't be made inside it
        let new = locked.join("xbox");
        let problem = check(new.to_str().unwrap()).unwrap().problem.unwrap();
        assert!(
            problem.contains("No permission to make") && problem.contains("mkdir"),
            "{problem}"
        );

        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn root_is_not_stopped_by_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let locked = dir.path().join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
        let result = check_folder(&locked, true);
        assert!(result.problem.is_none(), "{:?}", result.problem);
        let result = check_folder(&locked.join("xbox"), true);
        assert!(result.problem.is_none() && result.will_create);
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}
