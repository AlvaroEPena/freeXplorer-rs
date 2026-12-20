//! The operating system specific parts: finding the disks that are connected, opening one raw,
//! and a few small things a long job wants from the OS.
#![deny(unsafe_code)]

use std::io;
use std::path::Path;

use fx_core::backup::DestinationInfo;
use fx_core::device::Device;
use fx_core::overlay::DriveIdentity;
use fx_core::size;

mod raw;
pub mod safety;

// These are plain text and file reading, so they build everywhere and the tests run on any system.
// Only the Linux and macOS code below uses them for real.
#[allow(dead_code)]
mod diskutil;
#[allow(dead_code)]
mod fsinfo;
#[allow(dead_code)]
mod sysfs;

#[cfg(unix)]
mod unix;

#[cfg(unix)]
mod driver;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as sys;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as sys;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as sys;

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod other;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
use other as sys;

/// A disk as the operating system lists it. `id` is what the user types after "disk:", a number
/// on Windows (3), a device name elsewhere (sdb, disk2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskInfo {
    pub id: String,
    pub path: String,
    pub length: u64,
    /// How the system addresses the drive: the logical sector.
    pub sector_size: u32,
    /// What the drive stores, when the system says (0 when it doesn't). Larger than `sector_size`
    /// on a drive that shows 512-byte sectors and keeps 4096-byte ones (512e).
    pub physical_sector_size: u32,
    pub model: String,
    pub serial: String,
    pub bus: String,
    pub removable: bool,
    /// a file system on it is mounted, so it's a normal computer disk and not a console drive
    pub has_volumes: bool,
    /// the disk the operating system is running from
    pub is_system: bool,
}

impl DiskInfo {
    /// The sectors as people say it: how the system addresses the drive and, when it says and
    /// it differs, what the drive stores.
    pub fn sectors_text(&self) -> String {
        if self.physical_sector_size > self.sector_size && self.sector_size > 0 {
            format!(
                "{} B sectors, {} B physical",
                self.sector_size, self.physical_sector_size
            )
        } else {
            format!("{} B sectors", self.sector_size)
        }
    }

    /// The drive isn't addressed in 512-byte sectors, which is how a console drive normally is.
    pub fn has_unusual_sectors(&self) -> bool {
        self.sector_size != 512
    }

    /// What to tell about unusual sectors, if they are.
    pub fn sectors_hint(&self) -> Option<String> {
        self.has_unusual_sectors().then(|| {
            format!(
                "A console drive is normally addressed in 512-byte sectors and this one reports {}-byte sectors. That is usually the USB adapter's 4K mode. The program works in bytes, so the contents can still be read, but if nothing is recognised, try another adapter or mode.",
                self.sector_size
            )
        })
    }

    /// What a changes file is tied to for this drive. The key says it is a physical drive and
    /// nothing about how it is connected: the length and what is stored on the drive, which the
    /// changes file checks as well, tell drives apart. So the same drive on another port
    /// (`/dev/sdb` one day and `/dev/sdc` the next, another disk number, another USB adapter,
    /// one that shows 512-byte sectors or one that shows 4096-byte ones) still fits. How it is
    /// connected goes in a note for people to read.
    pub fn drive_identity(&self) -> DriveIdentity {
        let serial = self.serial.trim();
        let mut note = format!("{}, {}", self.display(), self.path);
        if !serial.is_empty() {
            note.push_str(&format!(", serial {serial}"));
        }
        DriveIdentity {
            key: "physical-v2".into(),
            // changes files made before were tied to the connection as well
            earlier: vec![self.identity_key()],
            note,
        }
    }

    /// How versions before `drive_identity` tied a changes file to a drive: a serial number, or
    /// without one the OS disk id and path, with the reported geometry, model and bus. Kept so
    /// that the changes files they made still open, as long as the drive is connected as it was.
    pub fn identity_key(&self) -> String {
        let serial = self.serial.trim();
        if !serial.is_empty() {
            format!(
                "physical-v1|serial={serial}|model={}|length={}|sector={}|bus={}",
                self.model.trim(),
                self.length,
                self.sector_size,
                self.bus.trim()
            )
        } else {
            format!(
                "physical-v1|id={}|path={}|model={}|length={}|sector={}|bus={}",
                self.id,
                self.path,
                self.model.trim(),
                self.length,
                self.sector_size,
                self.bus.trim()
            )
        }
    }

    pub fn display(&self) -> String {
        let model = if self.model.trim().is_empty() {
            "Unknown drive"
        } else {
            self.model.as_str()
        };
        format!(
            "Disk {}: {} ({}, {})",
            self.id,
            model,
            size::format(self.length),
            self.bus
        )
    }
}

/// What a changes file is tied to for an image file: nothing about where it is kept, so an image
/// that was moved or renamed, or a copy of it, still fits. Its length and contents are checked as
/// well. Where it was is kept in a note for people to read.
pub fn image_drive_identity(path: &Path, length: u64, sector_size: u32) -> DriveIdentity {
    let full = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    DriveIdentity {
        key: "image-v2".into(),
        earlier: vec![image_identity(path, length, sector_size)],
        note: format!("Backup file {} ({})", full.display(), size::format(length)),
    }
}

/// What ties a changes file to the files of a USB drive. Like for an image, it is the kind of
/// drive, which doesn't change with where it is mounted, and the length and what is stored on it
/// are looked at besides. The folder is only told to the person.
pub fn usb_drive_identity(folder: &Path, length: u64) -> DriveIdentity {
    let full = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    DriveIdentity {
        key: "usb-v1".into(),
        earlier: Vec::new(),
        note: format!("USB drive in {} ({})", full.display(), size::format(length)),
    }
}

/// How versions before `image_drive_identity` tied a changes file to an image: by the path it
/// had. Kept so that the changes files they made still open while the image is where it was.
pub fn image_identity(path: &Path, length: u64, sector_size: u32) -> String {
    let full = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    format!(
        "image-v1|path={}|length={length}|sector={sector_size}",
        full.to_string_lossy()
    )
}

/// Reads "disk:3", or whatever else this OS calls a disk by (\\.\PhysicalDrive3, /dev/sdb).
pub fn parse_disk_spec(spec: &str) -> Option<String> {
    let spec = spec.trim();
    match spec.get(..5) {
        Some(prefix) if prefix.eq_ignore_ascii_case("disk:") => sys::normalize_id(&spec[5..]),
        _ => sys::parse_path(spec),
    }
}

/// Looks at every disk without reading from it, so it doesn't need elevation.
pub fn list_disks() -> Vec<DiskInfo> {
    sys::list_disks()
}

/// Opens a disk for raw access. Writing is only allowed by `safety::check_write` and that is
/// the caller's job, this does what it's told.
pub fn open_disk(disk: &DiskInfo, writable: bool) -> io::Result<Device> {
    open_disk_with_policy(disk, writable, false)
}

/// Opens a disk after refreshing and validating its identity and current safety state.
/// `allow_pc_disk` only overrides the mounted-volume guard; the system disk is never writable.
pub fn open_disk_with_policy(disk: &DiskInfo, writable: bool, allow_pc_disk: bool) -> io::Result<Device> {
    sys::open_disk(disk, writable, allow_pc_disk)
}

/// Shared validation used by each platform immediately before opening the raw device.
pub(crate) fn validate_open(
    selected: &DiskInfo,
    current: &DiskInfo,
    writable: bool,
    allow_pc_disk: bool,
) -> io::Result<()> {
    safety::check_same_device(selected, current).map_err(io::Error::other)?;
    if writable {
        safety::check_write(current, allow_pc_disk)
            .map_err(|message| io::Error::new(io::ErrorKind::PermissionDenied, message))?;
    }
    Ok(())
}

/// Whether the process can open raw disks without further ado.
pub fn is_elevated() -> bool {
    sys::is_elevated()
}

/// What `fx_core::backup::check_destination` needs to know about the place a file is going.
pub fn destination_info(path: &Path) -> DestinationInfo {
    sys::destination_info(path)
}

/// Shows a folder (or opens a web address) in whatever the system uses for that.
pub fn open_in_shell(target: &str) {
    use std::process::Command;
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("explorer.exe");
        c.arg(target).creation_flags(CREATE_NO_WINDOW);
        c
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut c = Command::new("open");
        c.arg(target);
        c
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let mut command = {
        let mut c = Command::new("xdg-open");
        c.arg(target);
        c
    };
    let _ = command.spawn();
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const DRIVER_PAGE: &str = "https://winfsp.dev/rel/";

/// Installs what mounting needs, where the system has a package manager that can do it. Waits for
/// it to finish. The error is something to show as it is.
pub fn install_driver_package() -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // winget says this when the package is there already
        const ALREADY_INSTALLED: i32 = 0x8A15_002Bu32 as i32;
        let output = std::process::Command::new("winget")
            .args([
                "install",
                "-e",
                "--id",
                "WinFsp.WinFsp",
                "--silent",
                "--accept-package-agreements",
                "--accept-source-agreements",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|_| {
                format!(
                    "winget isn't available here, so the driver can't be installed from the window. Download WinFsp from {DRIVER_PAGE} and install it yourself."
                )
            })?;
        match output.status.code() {
            Some(0) | Some(ALREADY_INSTALLED) => Ok(()),
            _ => {
                let text = String::from_utf8_lossy(&output.stdout);
                let tail: Vec<&str> = text.lines().rev().filter(|l| !l.trim().is_empty()).take(3).collect();
                Err(format!(
                    "The install didn't finish ({}). {}\nYou can also download WinFsp from {DRIVER_PAGE}.",
                    output.status,
                    tail.into_iter().rev().collect::<Vec<_>>().join(" ")
                ))
            }
        }
    }
    #[cfg(unix)]
    {
        driver::install()
    }
    #[cfg(not(any(windows, unix)))]
    Err("Install FUSE with your package manager (for example: sudo apt install fuse3).".to_string())
}

/// Keeps the computer from going to sleep in the middle of a backup while this is alive.
pub struct KeepAwake {
    _request: sys::Awake,
}

impl KeepAwake {
    pub fn new(reason: &str) -> KeepAwake {
        KeepAwake {
            _request: sys::Awake::new(reason),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(id: &str, path: &str, serial: &str, model: &str, bus: &str) -> DiskInfo {
        DiskInfo {
            id: id.into(),
            path: path.into(),
            length: 250_059_350_016,
            sector_size: 512,
            physical_sector_size: 0,
            model: model.into(),
            serial: serial.into(),
            bus: bus.into(),
            removable: true,
            has_volumes: false,
            is_system: false,
        }
    }

    #[test]
    fn sectors_are_told_the_way_people_say_them() {
        let mut drive = disk("sdb", "/dev/sdb", "", "ST9250315AS", "USB");
        assert_eq!(drive.sectors_text(), "512 B sectors");
        assert!(!drive.has_unusual_sectors() && drive.sectors_hint().is_none());

        // 512e: addressed in 512 and stored in 4096, which is the usual laptop drive and nothing to warn about
        drive.physical_sector_size = 4096;
        assert_eq!(drive.sectors_text(), "512 B sectors, 4096 B physical");
        assert!(drive.sectors_hint().is_none());

        // an adapter that shows 4096: unusual for a console drive
        drive.sector_size = 4096;
        assert_eq!(drive.sectors_text(), "4096 B sectors");
        assert!(drive.has_unusual_sectors());
        let hint = drive.sectors_hint().unwrap();
        assert!(hint.contains("4096-byte sectors") && hint.contains("4K mode"), "{hint}");
    }

    #[test]
    fn a_drive_keeps_its_identity_wherever_it_is_connected() {
        let first = disk("sdb", "/dev/sdb", "5VP4XYZ", "ST9250315AS", "USB").drive_identity();
        // another port, another adapter that gives other words for it, no serial at all
        for other in [
            disk("sdc", "/dev/sdc", "5VP4XYZ", "ST9250315AS", "USB"),
            disk("sdc", "/dev/sdc", "", "Mass Storage", "SATA"),
            disk("3", "\\\\.\\PhysicalDrive3", "ADAPTER-0001", "USB Device", "USB"),
        ] {
            let identity = other.drive_identity();
            assert_eq!(identity.key, first.key);
            // what people read does tell them apart
            assert_ne!(identity.note, first.note);
        }
        assert!(
            first.note.contains("/dev/sdb") && first.note.contains("5VP4XYZ"),
            "{}",
            first.note
        );
    }

    #[test]
    fn changes_made_by_earlier_versions_are_still_recognised() {
        let disk = disk("sdb", "/dev/sdb", "", "ST9250315AS", "USB");
        let identity = disk.drive_identity();
        // the way it was written then, and it still is for those who ask
        assert_eq!(identity.earlier, vec![disk.identity_key()]);
        assert!(disk.identity_key().starts_with("physical-v1|id=sdb|path=/dev/sdb"));
        let with_serial = self::disk("sdb", "/dev/sdb", "5VP4XYZ", "ST9250315AS", "USB");
        assert!(with_serial.identity_key().starts_with("physical-v1|serial=5VP4XYZ"));
    }

    #[test]
    fn an_image_keeps_its_identity_when_it_is_moved() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("drive.img");
        let second = dir.path().join("moved").join("Backup of drive.img");
        std::fs::create_dir_all(second.parent().unwrap()).unwrap();
        std::fs::write(&first, b"x").unwrap();
        std::fs::write(&second, b"x").unwrap();

        let a = image_drive_identity(&first, 64 << 20, 512);
        let b = image_drive_identity(&second, 64 << 20, 512);
        assert_eq!(a.key, b.key);
        assert_ne!(a.note, b.note);
        // an earlier version tied it to where it was
        assert_eq!(a.earlier, vec![image_identity(&first, 64 << 20, 512)]);
        assert_ne!(a.earlier, b.earlier);
        assert!(a.note.contains("drive.img") && a.note.contains("64"), "{}", a.note);
    }
}
