use std::path::{Path, PathBuf};
use std::sync::Arc;

use fx_core::device::{BlockDevice, Device, FileDevice, SliceDevice};
use fx_core::fatx::FatxVolume;
use fx_core::overlay::{DriveIdentity, OverlayDevice};
use fx_core::size;
use fx_core::usb::UsbDataDevice;
use fx_core::xbox360::layout;
use fx_core::xbox360::scanner::{self, DetectedPartition, DriveKind, DriveScan};
use fx_platform::{DiskInfo, safety};

use crate::args::Args;
use crate::{CliError, Context, say};

/// How to treat the drive or image, for every command that opens one.
///
/// * `--diff FILE` keeps every change in FILE and never writes to the drive (see
///   `fx_core::overlay`). The drive is opened read-only even for commands that write.
/// * `--offset` and `--size` say the FATX partition starts at this byte of the drive or image
///   and is this long, for dumps and drives that aren't laid out like a console's.
/// * `--cutname` shortens names longer than 42 characters instead of refusing them.
#[derive(Debug, Default, Clone)]
pub struct TargetOptions {
    pub diff: Option<PathBuf>,
    pub offset: Option<u64>,
    pub size: Option<u64>,
    pub cutname: bool,
}

impl TargetOptions {
    const VALUES: [&'static str; 3] = ["diff", "offset", "size"];
    const ALL: [&'static str; 4] = ["diff", "offset", "size", "cutname"];

    /// The command's own options that take a value, and these.
    pub fn values(own: &[&'static str]) -> Vec<&'static str> {
        own.iter().copied().chain(Self::VALUES).collect()
    }

    /// Every option the command knows, and these.
    pub fn known(own: &[&'static str]) -> Vec<&'static str> {
        own.iter().copied().chain(Self::ALL).collect()
    }

    pub fn from_args(a: &Args) -> Result<TargetOptions, CliError> {
        let size = match a.get("size") {
            Some(text) => Some(crate::sizes::parse(text)?),
            None if a.has("size") => return Err(CliError::Usage("--size needs a value".into())),
            None => None,
        };
        let offset = a.get("offset").map(crate::sizes::parse_position).transpose()?;
        Ok(TargetOptions {
            diff: a.get("diff").map(PathBuf::from),
            offset,
            size,
            cutname: a.has("cutname"),
        })
    }

    /// Says out loud that nothing will reach the drive, so nobody has to wonder.
    pub fn announce(&self, ctx: &mut Context, writing: bool) {
        if let Some(path) = &self.diff
            && writing
        {
            say!(
                ctx,
                "Changes go to {} and the drive itself isn't touched.",
                path.display()
            );
        }
    }
}

/// What the user pointed us at: a physical disk, an image file or the folder of a USB drive.
pub struct Target {
    pub device: Device,
    pub description: String,
    pub disk: Option<DiskInfo>,
    /// The files of a USB drive that the console made, which isn't laid out like a hard drive.
    pub usb: bool,
}

impl Target {
    /// What binds a .fxdiff file to this disk/image: what kind of drive it is, which is the same
    /// wherever it is plugged in or kept, together with its size and contents, and a note on how
    /// it is connected right now.
    pub fn identity(&self) -> DriveIdentity {
        match &self.disk {
            Some(disk) => disk.drive_identity(),
            None if self.usb => fx_platform::usb_drive_identity(Path::new(self.device.name()), self.device.len()),
            None => fx_platform::image_drive_identity(
                Path::new(self.device.name()),
                self.device.len(),
                self.device.sector_size(),
            ),
        }
    }

    /// Opens the drive or image and then puts what `options` asks for on top of it. With a
    /// changes file the drive is opened read-only whatever `writable` says, so there is no way
    /// for a mistake further on to write to it.
    pub fn open_with(
        spec: &str,
        writable: bool,
        allow_pc_disk: bool,
        options: &TargetOptions,
    ) -> Result<Target, CliError> {
        let mut target = Target::open(spec, writable && options.diff.is_none(), allow_pc_disk)?;

        if let Some(path) = &options.diff {
            if !writable && !path.exists() {
                return Err(CliError::Failed(format!(
                    "{} doesn't exist yet. It's made the first time something is written with --diff.",
                    path.display()
                )));
            }
            if let (Ok(a), Ok(b)) = (std::fs::canonicalize(spec), std::fs::canonicalize(path))
                && a == b
            {
                return Err(CliError::Usage(
                    "the changes file can't be the image itself, give --diff another file".into(),
                ));
            }
            let identity = target.identity();
            let overlay = if writable {
                OverlayDevice::open_with_drive(target.device.clone(), path, &identity)
            } else {
                OverlayDevice::open_read_only_with_drive(target.device.clone(), path, &identity)
            }
            .map_err(|e| CliError::Failed(format!("can't use {} for the changes: {e}", path.display())))?;
            target.device = Arc::new(overlay);
        }

        if options.offset.is_some() || options.size.is_some() {
            let total = target.device.len();
            let start = options.offset.unwrap_or(0);
            if start >= total {
                return Err(CliError::Usage(format!(
                    "--offset 0x{start:X} is past the end of {} ({total} bytes)",
                    target.description
                )));
            }
            let length = options.size.unwrap_or(total - start);
            if start.checked_add(length).is_none_or(|end| end > total) {
                return Err(CliError::Usage(format!(
                    "--offset 0x{start:X} and --size {length} don't fit in {} ({total} bytes)",
                    target.description
                )));
            }
            let slice = SliceDevice::new(target.device.clone(), start, length / 512 * 512, writable)?;
            if !FatxVolume::has_signature(&slice) {
                return Err(CliError::Failed(format!(
                    "there's no XTAF or FATX signature at 0x{start:X}. The partition's first bytes should read XTAF."
                )));
            }
            target.description = format!("{} (partition at 0x{start:X})", target.description);
            target.device = Arc::new(slice);
        }
        Ok(target)
    }

    pub fn open(spec: &str, writable: bool, allow_pc_disk: bool) -> Result<Target, CliError> {
        // the tests hand over drives that exist only in memory, such as one that does whole
        // sectors of 4096 bytes and nothing else
        #[cfg(test)]
        if let Some(device) = crate::testing::registered(spec) {
            return Ok(Target {
                device,
                description: spec.to_string(),
                disk: None,
                usb: false,
            });
        }
        if let Some(id) = fx_platform::parse_disk_spec(spec) {
            let info = fx_platform::list_disks()
                .into_iter()
                .find(|d| d.id == id)
                .ok_or_else(|| {
                    CliError::Failed(format!("there's no disk {id}. Run \"list\" to see what's connected."))
                })?;
            if writable {
                safety::check_write(&info, allow_pc_disk).map_err(CliError::Failed)?;
            }
            let device = fx_platform::open_disk_with_policy(&info, writable, allow_pc_disk)?;
            return Ok(Target {
                device,
                description: info.display(),
                disk: Some(info),
                usb: false,
            });
        }

        if Path::new(spec).is_dir() {
            let device = UsbDataDevice::open(spec, writable)
                .map_err(|e| CliError::Failed(format!("can't use \"{spec}\" as the folder of a USB drive: {e}")))?;
            let files = device.file_lengths().len();
            let description = format!(
                "USB drive in {} ({}, {files} files)",
                device.name(),
                size::format(device.len())
            );
            return Ok(Target {
                device: Arc::new(device),
                description,
                disk: None,
                usb: true,
            });
        }

        if !Path::new(spec).is_file() {
            return Err(CliError::Failed(format!(
                "can't find \"{spec}\". Give a disk like disk:3, the path of an image file or the folder a USB drive is mounted in."
            )));
        }
        let device = FileDevice::open(spec, writable)?;
        let description = device_name(&device);
        Ok(Target {
            device: Arc::new(device),
            description,
            disk: None,
            usb: false,
        })
    }
}

fn device_name(device: &FileDevice) -> String {
    device.name().to_string()
}

pub fn describe(kind: DriveKind) -> &'static str {
    match kind {
        DriveKind::Xbox360Drive => "Xbox 360 drive",
        DriveKind::SinglePartition => "single FATX partition image",
        DriveKind::MemoryUnit => "Xbox 360 memory unit",
        DriveKind::Devkit => "Xbox 360 devkit drive",
        DriveKind::UsbDrive => "Xbox 360 USB drive",
        DriveKind::Unknown => "no Xbox 360 partitions found",
    }
}

/// The partition the user asked for, or the obvious one if they didn't say.
pub fn pick(scan: &DriveScan, name: Option<&str>) -> Result<DetectedPartition, CliError> {
    let Some(name) = name else {
        let mountable: Vec<&DetectedPartition> = scan.partitions.iter().filter(|p| p.can_mount()).collect();
        return match mountable.as_slice() {
            [only] => Ok((*only).clone()),
            [] => Err(CliError::Usage("there are no FATX partitions here to open".into())),
            many => Err(CliError::Usage(format!(
                "say which partition: {}",
                many.iter().map(|p| p.id()).collect::<Vec<_>>().join(", ")
            ))),
        };
    };

    let id = if name.eq_ignore_ascii_case(scanner::SINGLE_PARTITION_ID) {
        scanner::SINGLE_PARTITION_ID.to_string()
    } else {
        layout::normalize(name)
    };
    let found = scan.partitions.iter().find(|p| p.id() == id).ok_or_else(|| {
        CliError::Usage(format!(
            "there's no partition called \"{name}\" here. Try: {}",
            scan.partitions.iter().map(|p| p.id()).collect::<Vec<_>>().join(", ")
        ))
    })?;
    if !found.can_mount() {
        return Err(CliError::Usage(if found.spec.is_fatx() {
            format!("{} has no FATX volume on it yet. Format it first.", found.name())
        } else {
            format!("{} isn't a FATX partition and can't be opened.", found.name())
        }));
    }
    Ok(found.clone())
}

/// A target, its detected partitions, and one opened volume.
pub struct Session {
    pub partition: DetectedPartition,
    pub volume: FatxVolume,
    /// The whole drive (or image) the volume is on, for looking at it again from scratch.
    pub device: Device,
}

impl Session {
    pub fn open_with(
        spec: &str,
        partition: Option<&str>,
        write: bool,
        allow_pc_disk: bool,
        options: &TargetOptions,
    ) -> Result<Session, CliError> {
        Self::open_inner(spec, partition, write, allow_pc_disk, options, true)
    }

    /// Opens a volume for fsck itself. Unlike ordinary write commands, fsck must be allowed
    /// to inspect an already damaged volume; `check()` decides whether repair is safe.
    pub fn open_for_fsck(
        spec: &str,
        partition: Option<&str>,
        write: bool,
        allow_pc_disk: bool,
        options: &TargetOptions,
    ) -> Result<Session, CliError> {
        Self::open_inner(spec, partition, write, allow_pc_disk, options, false)
    }

    fn open_inner(
        spec: &str,
        partition: Option<&str>,
        write: bool,
        allow_pc_disk: bool,
        options: &TargetOptions,
        check_integrity: bool,
    ) -> Result<Session, CliError> {
        let target = Target::open_with(spec, write, allow_pc_disk, options)?;
        let scan = scanner::scan(target.device.as_ref())?;
        let partition = pick(&scan, partition)?;
        let mut volume = scanner::open_partition(&target.device, &partition, write)?;
        volume.set_shorten_names(options.cutname);
        if write {
            if check_integrity {
                let report = volume.check(false, |_| {})?;
                if report.errors() > 0 {
                    return Err(CliError::Failed(format!(
                        "refusing to open {} read/write: fsck found {} structural error(s). Copy your data off and inspect the volume before modifying it",
                        partition.name(),
                        report.errors()
                    )));
                }
            }
            volume.scan_free_space(|_| {})?;
        }
        Ok(Session {
            partition,
            volume,
            device: target.device.clone(),
        })
    }
}

/// The first word after the target may be a partition name or already the path. Returns the
/// partition name (if it was one) and the words that are left.
pub fn split_partition(positional: &[String]) -> (Option<String>, Vec<String>) {
    let Some(first) = positional.first() else {
        return (None, Vec::new());
    };
    let looks_like_path = first.contains(['\\', '/', '.', ':']);
    if !looks_like_path && is_partition_name(first) {
        return (Some(first.clone()), positional[1..].to_vec());
    }
    (None, positional.to_vec())
}

fn is_partition_name(text: &str) -> bool {
    if text.eq_ignore_ascii_case(scanner::SINGLE_PARTITION_ID) {
        return true;
    }
    [
        layout::CONTENT_ID,
        layout::COMPAT_ID,
        layout::SYSTEM_EXT_ID,
        layout::SYSTEM_EXT2_ID,
        layout::SYSTEM_CACHE_ID,
        layout::GAME_CACHE_ID,
        layout::DASHBOARD_ID,
    ]
    .contains(&layout::normalize(text).as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_short_names_and_the_devkit_dashboard_are_partition_names_too() {
        for name in ["x2", "x1", "se1", "se2", "sc", "gc", "dashboard", "xdv", "XDV"] {
            let (partition, rest) = split_partition(&words(&[name, "\\Content"]));
            assert_eq!(partition.as_deref(), Some(name), "{name}");
            assert_eq!(rest, ["\\Content"], "{name}");
        }
        // a path is still a path
        let (partition, rest) = split_partition(&words(&["\\dashboard"]));
        assert_eq!(partition, None);
        assert_eq!(rest, ["\\dashboard"]);
    }

    #[test]
    fn a_partition_name_is_split_off() {
        let (partition, rest) = split_partition(&words(&["content", "\\Content"]));
        assert_eq!(partition.as_deref(), Some("content"));
        assert_eq!(rest, ["\\Content"]);
        let (partition, _) = split_partition(&words(&["Data"]));
        assert_eq!(partition.as_deref(), Some("Data"));
    }

    #[test]
    fn a_path_is_left_alone() {
        for first in ["\\Content", "/Content", "save.bin", "C:"] {
            let (partition, rest) = split_partition(&words(&[first, "x"]));
            assert!(partition.is_none(), "{first}");
            assert_eq!(rest.len(), 2);
        }
        let (partition, rest) = split_partition(&words(&["Games"]));
        assert!(partition.is_none());
        assert_eq!(rest, ["Games"]);
    }
}
