//! The parts Linux and macOS have in common.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use fx_core::backup::DestinationInfo;

use crate::fsinfo;

pub fn is_root() -> bool {
    rustix::process::geteuid().is_root()
}

/// The closest folder to this path that exists, which is where the room can be asked about.
fn existing_ancestor(path: &Path) -> PathBuf {
    let mut current = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    while !current.exists() {
        match current.parent() {
            Some(parent) => current = parent.to_path_buf(),
            None => break,
        }
    }
    current
}

fn free_bytes(path: &Path) -> Option<u64> {
    let stats = rustix::fs::statvfs(path).ok()?;
    Some(stats.f_bavail * stats.f_frsize)
}

/// The file system a path is on, and where it is mounted.
#[cfg(target_os = "linux")]
fn file_system(path: &Path) -> Option<(String, String)> {
    let mounts = crate::sysfs::mounts(&crate::sysfs::Roots::real());
    let full = std::fs::canonicalize(path).ok()?;
    mounts
        .into_iter()
        .filter(|m| full.starts_with(&m.mount_point))
        .max_by_key(|m| m.mount_point.len())
        .map(|m| (m.fs_type, m.mount_point))
}

/// One line of what `mount` prints on macOS, such as
/// `/dev/disk3s1 on /System/Volumes/Data (apfs, local, journaled)`: the file system and where it is
/// mounted.
#[cfg(any(target_os = "macos", test))]
fn parse_mount_line(line: &str) -> Option<(String, String)> {
    let (_, rest) = line.trim_end().split_once(" on ")?;
    // the options group has to be closed, or the line was cut
    let rest = rest.strip_suffix(')')?;
    let options = rest.rfind(" (")?;
    let mount_point = rest[..options].to_string();
    let fs_type = rest[options + 2..].split(',').next()?.trim().to_string();
    (!fs_type.is_empty() && !mount_point.is_empty()).then_some((fs_type, mount_point))
}

/// The one of these mounts that the path is on: the one mounted deepest that holds it.
#[cfg(any(target_os = "macos", test))]
fn deepest_mount(mounts: &[(String, String)], full: &Path) -> Option<(String, String)> {
    mounts
        .iter()
        .filter(|(_, mount_point)| full.starts_with(mount_point))
        .max_by_key(|(_, mount_point)| mount_point.len())
        .cloned()
}

#[cfg(target_os = "macos")]
fn file_system(path: &Path) -> Option<(String, String)> {
    let output = Command::new("/sbin/mount").output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let mounts: Vec<(String, String)> = text.lines().filter_map(parse_mount_line).collect();
    deepest_mount(&mounts, &std::fs::canonicalize(path).ok()?)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn file_system(_path: &Path) -> Option<(String, String)> {
    None
}

pub fn destination_info(path: &Path) -> DestinationInfo {
    let place = existing_ancestor(path);
    let (file_system, root) = file_system(&place).unwrap_or_default();
    let traits = fsinfo::classify(&file_system);
    DestinationInfo {
        root: if root.is_empty() {
            place.to_string_lossy().into_owned()
        } else {
            root
        },
        free_bytes: free_bytes(&place),
        supports_sparse: traits.sparse,
        max_file_size: traits.max_file_size,
        network: traits.network,
        file_system,
    }
}

/// Keeps the computer awake by running a program that does that for as long as it lives. If the
/// system hasn't got one the work just goes ahead without it.
pub struct Awake(Option<Child>);

impl Awake {
    pub fn new(reason: &str) -> Awake {
        #[cfg(target_os = "macos")]
        let command = Command::new("caffeinate")
            .arg("-i")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        #[cfg(not(target_os = "macos"))]
        let command = Command::new("systemd-inhibit")
            .args([
                "--what=sleep:idle",
                "--who=freeXplorer-rs",
                &format!("--why={reason}"),
                "--mode=block",
                "sleep",
                "infinity",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        #[cfg(target_os = "macos")]
        let _ = reason;
        Awake(command.ok())
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        if let Some(child) = &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_mount_gives_the_file_system_and_where_it_is() {
        assert_eq!(
            parse_mount_line("/dev/disk3s1 on /System/Volumes/Data (apfs, local, journaled, nobrowse)"),
            Some(("apfs".to_string(), "/System/Volumes/Data".to_string()))
        );
        assert_eq!(
            parse_mount_line("/dev/disk4s1 on /Volumes/XBOX 360 (exfat, local, nodev, nosuid)"),
            Some(("exfat".to_string(), "/Volumes/XBOX 360".to_string()))
        );
        // a mount point with " (" in it is still found by the last group
        assert_eq!(
            parse_mount_line("/dev/disk5 on /Volumes/Backup (old) (msdos, local)"),
            Some(("msdos".to_string(), "/Volumes/Backup (old)".to_string()))
        );
        assert_eq!(
            parse_mount_line("map auto_home on /System/Volumes/Data/home (autofs"),
            None
        );
        assert_eq!(parse_mount_line("not a mount line"), None);
    }

    #[test]
    fn the_mount_a_path_is_on_is_the_deepest_one_that_holds_it() {
        let mounts: Vec<(String, String)> = [
            "/dev/disk1s1 on / (apfs, local)",
            "/dev/disk3s1 on /Volumes (apfs, local)",
            "/dev/disk4s1 on /Volumes/XBOX (exfat, local)",
        ]
        .iter()
        .filter_map(|line| parse_mount_line(line))
        .collect();
        let on = |path: &str| deepest_mount(&mounts, Path::new(path)).map(|(fs, at)| format!("{fs} {at}"));
        assert_eq!(on("/Volumes/XBOX/Content").as_deref(), Some("exfat /Volumes/XBOX"));
        assert_eq!(on("/Volumes/Other/file").as_deref(), Some("apfs /Volumes"));
        assert_eq!(on("/Users/me").as_deref(), Some("apfs /"));
    }
}
