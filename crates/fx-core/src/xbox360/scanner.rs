use std::sync::Arc;

use super::layout::{self, PartitionFileSystem, PartitionSpec};
use crate::device::{BlockDevice, Device, SliceDevice};
use crate::error::{Error, ErrorKind, Result};
use crate::fatx::{FatxVolume, Flavor, geometry::HEADER_SIZE};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveKind {
    /// doesn't look like anything known
    Unknown,
    /// a whole 360 drive, at least one FATX partition is where the console would put it
    Xbox360Drive,
    /// a dump of one FATX partition, signature right at the start
    SinglePartition,
    /// a memory unit, or a dump of one: its data partition is where one of those has it
    MemoryUnit,
    /// the drive of a development console: its first sector says where its partitions are
    Devkit,
    /// the drive that the files of a USB stick make, which has its partitions at their own places
    UsbDrive,
}

#[derive(Debug, Clone)]
pub struct DetectedPartition {
    pub spec: PartitionSpec,
    pub has_signature: bool,
    pub flavor: Option<Flavor>,
}

impl DetectedPartition {
    pub fn id(&self) -> &str {
        self.spec.id
    }

    pub fn name(&self) -> &str {
        self.spec.name
    }

    pub fn offset(&self) -> u64 {
        self.spec.offset
    }

    pub fn length(&self) -> u64 {
        self.spec.length
    }

    pub fn can_mount(&self) -> bool {
        self.spec.is_fatx() && self.has_signature
    }
}

#[derive(Debug, Clone)]
pub struct DriveScan {
    pub kind: DriveKind,
    pub visible_length: u64,
    pub has_security_sector: bool,
    pub partitions: Vec<DetectedPartition>,
}

pub const SINGLE_PARTITION_ID: &str = "image";

pub fn scan(device: &dyn BlockDevice) -> Result<DriveScan> {
    if device.len() >= HEADER_SIZE
        && let Some(flavor) = signature_at(device, 0)?
    {
        // a memory unit has a signature here too, and another one where its data partition starts
        if let Some(scan) = scan_memory_unit(device)? {
            return Ok(scan);
        }
        let spec = PartitionSpec {
            id: SINGLE_PARTITION_ID,
            name: "Partition image",
            offset: 0,
            length: device.len() / 512 * 512,
            file_system: PartitionFileSystem::Fatx,
            description: "A single FATX partition.",
        };
        return Ok(DriveScan {
            kind: DriveKind::SinglePartition,
            visible_length: spec.length,
            has_security_sector: false,
            partitions: vec![DetectedPartition {
                spec,
                has_signature: true,
                flavor: Some(flavor),
            }],
        });
    }

    let visible = layout::visible_length(device)?;
    let security = layout::looks_like_security_sector(device)?;
    let mut found = Vec::new();
    let mut any_fatx = false;

    for spec in layout::partitions(visible) {
        if spec.length == 0 || spec.end() > device.len() {
            continue;
        }
        if !spec.is_fatx() {
            found.push(DetectedPartition {
                spec,
                has_signature: false,
                flavor: None,
            });
            continue;
        }
        let flavor = signature_at(device, spec.offset)?;
        any_fatx |= flavor.is_some();
        found.push(DetectedPartition {
            spec,
            has_signature: flavor.is_some(),
            flavor,
        });
    }

    // A hard drive is what's tried first, so anything that was recognised before still is.
    if !any_fatx {
        if let Some(scan) = scan_memory_unit(device)? {
            return Ok(scan);
        }
        // A header that points at volumes that are there is the best evidence there is, better
        // than a volume being where a USB drive keeps its own, which a devkit's can be too. A
        // header that only has the right id is the least, so it is left for last.
        if let Some(scan) = scan_devkit(device, true)? {
            return Ok(scan);
        }
        if let Some(scan) = scan_usb(device)? {
            return Ok(scan);
        }
        if let Some(scan) = scan_devkit(device, false)? {
            return Ok(scan);
        }
    }

    Ok(DriveScan {
        kind: if any_fatx {
            DriveKind::Xbox360Drive
        } else {
            DriveKind::Unknown
        },
        visible_length: visible,
        has_security_sector: security,
        partitions: found,
    })
}

/// A memory unit is believed when a signature is where its data partition starts. Its system
/// partition may well not be formatted, that one is just listed as not there yet.
fn scan_memory_unit(device: &dyn BlockDevice) -> Result<Option<DriveScan>> {
    let length = device.len() / 512 * 512;
    if length < layout::MEMORY_UNIT_DATA_OFFSET + HEADER_SIZE
        || signature_at(device, layout::MEMORY_UNIT_DATA_OFFSET)?.is_none()
    {
        return Ok(None);
    }
    let mut partitions = Vec::new();
    for spec in layout::memory_unit_partitions(length) {
        let flavor = signature_at(device, spec.offset)?;
        partitions.push(DetectedPartition {
            spec,
            has_signature: flavor.is_some(),
            flavor,
        });
    }
    Ok(Some(DriveScan {
        kind: DriveKind::MemoryUnit,
        visible_length: length,
        has_security_sector: false,
        partitions,
    }))
}

/// The drive of a USB stick is believed when one of the places its partitions go has a
/// signature. Those that don't have one are left out, except the content partition, which is
/// what there is on one that has been set up and not used.
fn scan_usb(device: &dyn BlockDevice) -> Result<Option<DriveScan>> {
    let length = device.len() / 512 * 512;
    let mut partitions = Vec::new();
    let mut any_fatx = false;
    for spec in layout::usb_partitions(length) {
        let flavor = signature_at(device, spec.offset)?;
        any_fatx |= flavor.is_some();
        if flavor.is_some() || spec.id == layout::CONTENT_ID {
            partitions.push(DetectedPartition {
                spec,
                has_signature: flavor.is_some(),
                flavor,
            });
        }
    }
    if !any_fatx {
        return Ok(None);
    }
    Ok(Some(DriveScan {
        kind: DriveKind::UsbDrive,
        visible_length: length,
        has_security_sector: false,
        partitions,
    }))
}

/// A devkit drive is believed when a partition its header points at has a signature, or when the
/// header carries the id a console writes, so that one with nothing on it yet isn't taken for a blank
/// hard drive. A header alone, with some other id, is too easy to find in random data.
/// With `only_if_a_volume_is_there` only the first of those counts.
fn scan_devkit(device: &dyn BlockDevice, only_if_a_volume_is_there: bool) -> Result<Option<DriveScan>> {
    let Some(header) = layout::read_devkit_header(device)? else {
        return Ok(None);
    };
    let mut partitions = Vec::new();
    let mut any_fatx = false;
    for spec in header.partitions {
        let flavor = signature_at(device, spec.offset)?;
        any_fatx |= flavor.is_some();
        partitions.push(DetectedPartition {
            spec,
            has_signature: flavor.is_some(),
            flavor,
        });
    }
    if !any_fatx && (only_if_a_volume_is_there || header.id != layout::DEVKIT_HEADER_ID) {
        return Ok(None);
    }
    Ok(Some(DriveScan {
        kind: DriveKind::Devkit,
        visible_length: device.len() / 512 * 512,
        has_security_sector: false,
        partitions,
    }))
}

/// Opens a detected partition as a volume.
///
/// Content runs to the end of the drive, and where its FAT ends depends on exactly how long
/// it is. The console goes by the security sector's sector count, other tools might use the
/// whole disk. Guess wrong and every cluster is read from the wrong place, so when the first
/// guess doesn't produce a believable root directory the other one is tried.
pub fn open_partition(device: &Device, partition: &DetectedPartition, writable: bool) -> Result<FatxVolume> {
    if !partition.can_mount() {
        return Err(Error::fatx(
            ErrorKind::NotFatx,
            format!("{} has no FATX signature", partition.name()),
        ));
    }

    let alternative = (device.len() - partition.offset()) / 512 * 512;
    let can_retry = partition.id() == layout::CONTENT_ID && alternative != partition.length();
    let open = |length: u64| -> Result<FatxVolume> {
        let slice: Device = Arc::new(SliceDevice::new(device.clone(), partition.offset(), length, writable)?);
        FatxVolume::open(slice, writable)
    };

    let mut primary_opened = false;
    match open(partition.length()) {
        Ok(mut volume) => {
            if !can_retry || volume.root_looks_sane() {
                return Ok(volume);
            }
            primary_opened = true;
        }
        Err(err) if can_retry && err.kind().is_some() => {}
        Err(err) => return Err(err),
    }

    match open(alternative) {
        Ok(mut second) => {
            if second.root_looks_sane() {
                Ok(second)
            } else {
                Err(Error::fatx(
                    ErrorKind::Corrupt,
                    format!(
                        "{}: neither partition geometry produced a plausible root directory; refusing to mount it",
                        partition.name()
                    ),
                ))
            }
        }
        Err(err) if primary_opened && err.kind().is_some() => Err(Error::fatx(
            ErrorKind::Corrupt,
            format!(
                "{}: the primary geometry has an implausible root directory and the alternative geometry could not be opened ({err})",
                partition.name()
            ),
        )),
        Err(err) => Err(err),
    }
}

/// Where on a drive a volume's signature is, at every sector, wherever that is and whatever
/// kind of drive it is. It reads all of the drive, so it takes as long as copying it would, and
/// it is for finding where the partitions of a drive that isn't recognised start. `progress` gets
/// how much was looked at and how much there is.
pub fn find_volumes(device: &dyn BlockDevice, mut progress: impl FnMut(u64, u64)) -> Result<Vec<(u64, Flavor)>> {
    const SECTOR: u64 = 512;
    const CHUNK: u64 = 1 << 20;
    let length = device.len() / SECTOR * SECTOR;
    let mut found = Vec::new();
    let mut buffer = vec![0u8; CHUNK as usize];
    let mut at = 0;
    while at < length {
        let count = CHUNK.min(length - at) as usize;
        device.read_at(at, &mut buffer[..count])?;
        for sector in (0..count).step_by(SECTOR as usize) {
            if let Some(flavor) = Flavor::from_signature(&buffer[sector..sector + 4]) {
                found.push((at + sector as u64, flavor));
            }
        }
        at += count as u64;
        progress(at, length);
    }
    Ok(found)
}

fn signature_at(device: &dyn BlockDevice, offset: u64) -> Result<Option<Flavor>> {
    if device.len() < 4 || offset > device.len() - 4 {
        return Ok(None);
    }
    let mut sig = [0u8; 4];
    device.read_at(offset, &mut sig)?;
    Ok(Flavor::from_signature(&sig))
}
