//! The rules for letting this program write to a real disk. Reading is always allowed.

use crate::DiskInfo;

/// Reject a stale disk-list entry if the OS now reports different identity or geometry.
/// This is deliberately conservative: a disk number alone is not a stable identity.
pub fn check_same_device(selected: &DiskInfo, current: &DiskInfo) -> Result<(), String> {
    let same = selected.id == current.id
        && selected.path == current.path
        && selected.length == current.length
        && selected.sector_size == current.sector_size
        && selected.model.trim() == current.model.trim()
        && selected.serial.trim() == current.serial.trim()
        && selected.bus == current.bus
        && selected.removable == current.removable;
    if same {
        Ok(())
    } else {
        Err(format!(
            "Disk {} changed since it was selected (device identity or geometry no longer matches). Refresh the disk list and select it again.",
            selected.id
        ))
    }
}

pub fn check_write(disk: &DiskInfo, allow_pc_disk: bool) -> Result<(), String> {
    if disk.is_system {
        return Err(format!(
            "Disk {} is the disk this computer is running from. This program will never write to it.",
            disk.id
        ));
    }
    if disk.has_volumes && !allow_pc_disk {
        return Err(format!(
            "Disk {} has a file system mounted from it, so it looks like a normal computer disk and not an Xbox 360 drive. \
             If you're sure, pass --allow-pc-disk to the command line tool.",
            disk.id
        ));
    }
    Ok(())
}

/// What the user has to type before something destructive starts.
pub fn confirmation_phrase(disk: &DiskInfo) -> String {
    format!("disk {}", disk.id)
}

pub fn is_confirmed(disk: &DiskInfo, typed: Option<&str>) -> bool {
    typed.is_some_and(|t| t.trim().eq_ignore_ascii_case(&confirmation_phrase(disk)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(system: bool, volumes: bool) -> DiskInfo {
        DiskInfo {
            id: "3".into(),
            path: String::new(),
            length: 1 << 30,
            sector_size: 512,
            physical_sector_size: 0,
            model: "Test".into(),
            serial: String::new(),
            bus: "USB".into(),
            removable: true,
            has_volumes: volumes,
            is_system: system,
        }
    }

    #[test]
    fn the_system_disk_is_never_allowed() {
        assert!(check_write(&disk(true, true), true).is_err());
        assert!(check_write(&disk(true, false), true).is_err());
    }

    #[test]
    fn a_disk_with_volumes_needs_the_override() {
        assert!(check_write(&disk(false, true), false).is_err());
        assert!(check_write(&disk(false, true), true).is_ok());
        assert!(check_write(&disk(false, false), false).is_ok());
    }

    #[test]
    fn stale_disk_snapshots_are_rejected() {
        let original = disk(false, false);
        assert!(check_same_device(&original, &original).is_ok());

        let mut changed = original.clone();
        changed.length += 512;
        assert!(check_same_device(&original, &changed).is_err());

        let mut changed = original.clone();
        changed.model = "Different disk".into();
        assert!(check_same_device(&original, &changed).is_err());

        let mut changed = original.clone();
        changed.serial = "new-serial".into();
        assert!(check_same_device(&original, &changed).is_err());
    }

    #[test]
    fn confirmation_ignores_case_and_padding() {
        let d = disk(false, false);
        assert!(is_confirmed(&d, Some("  Disk 3 ")));
        assert!(!is_confirmed(&d, Some("disk 4")));
        assert!(!is_confirmed(&d, Some("yes")));
        assert!(!is_confirmed(&d, None));
    }
}
