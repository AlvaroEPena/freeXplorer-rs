use std::sync::Arc;

use super::formatter::{self, HddFormatOptions};
use super::layout::{self, SECURITY_SECTOR_OFFSET};
use super::scanner::{self, DriveKind};
use crate::device::{BlockDevice, Device, MemoryDevice};
use crate::fatx::{Flavor, Geometry};
use crate::testing::*;

const GIB: u64 = 1 << 30;
const ALL: [&str; 4] = ["sysext", "sysext2", "compat", "content"];

fn drive(length: u64) -> (Arc<MemoryDevice>, Device) {
    let device = Arc::new(MemoryDevice::new(length));
    let shared: Device = device.clone();
    (device, shared)
}

fn claim(device: &MemoryDevice, length: u64) {
    device
        .write_at(SECURITY_SECTOR_OFFSET + 0x58, &((length / 512) as u32).to_le_bytes())
        .unwrap();
}

#[test]
fn partitions_sit_end_to_end() {
    let parts = layout::partitions(500 * GIB);
    assert_eq!(parts.len(), 6);
    for pair in parts.windows(2) {
        assert_eq!(pair[0].end(), pair[1].offset);
    }
    assert_eq!(parts[0].offset, 0x80000);
    assert_eq!(parts.last().unwrap().end(), 500 * GIB);
}

#[test]
fn only_the_caches_are_not_fatx() {
    let ids: Vec<&str> = layout::partitions(100 * GIB)
        .iter()
        .filter(|p| !p.is_fatx())
        .map(|p| p.id)
        .collect();
    assert_eq!(ids, ["syscache", "gamecache"]);
}

#[test]
fn formatting_everything_then_scanning() {
    let (_, device) = drive(8 * GIB);
    formatter::format(&device, &ALL, &HddFormatOptions::default(), |_, _| {}).unwrap();

    let scan = scanner::scan(device.as_ref()).unwrap();
    assert_eq!(scan.kind, DriveKind::Xbox360Drive);
    let mountable: Vec<&str> = scan
        .partitions
        .iter()
        .filter(|p| p.can_mount())
        .map(|p| p.id())
        .collect();
    assert_eq!(mountable, ALL);

    let content = scan.partitions.iter().find(|p| p.id() == "content").unwrap();
    assert_eq!(content.length(), 8 * GIB - layout::CONTENT_OFFSET);
    assert!(
        scan.partitions
            .iter()
            .filter(|p| p.can_mount())
            .all(|p| p.flavor == Some(Flavor::Xbox360))
    );
}

#[test]
fn partitions_dont_trample_each_other() {
    let (_, device) = drive(8 * GIB);
    formatter::format(&device, &ALL, &HddFormatOptions::default(), |_, _| {}).unwrap();
    let scan = scanner::scan(device.as_ref()).unwrap();

    // fill each one with a recognisable file
    for p in scan.partitions.iter().filter(|p| p.can_mount()) {
        let mut volume = scanner::open_partition(&device, p, true).unwrap();
        let root = volume.root();
        let file = volume.create_file(root, "marker.bin").unwrap();
        let mark = p.id().as_bytes()[p.id().len() - 1];
        volume.write(file, 0, &vec![mark; 3_000_000]).unwrap();
    }

    for p in scan.partitions.iter().filter(|p| p.can_mount()) {
        let mut volume = scanner::open_partition(&device, p, false).unwrap();
        let file = volume.resolve("marker.bin").unwrap();
        let mark = p.id().as_bytes()[p.id().len() - 1];
        assert!(read_all(&mut volume, file).iter().all(|&b| b == mark), "{}", p.id());
        assert_clean(&mut volume);
    }
}

#[test]
fn formatting_leaves_the_drive_header_alone() {
    let inner: Device = Arc::new(MemoryDevice::new(8 * GIB));
    let recorder = Arc::new(RecordingDevice::new(inner));
    let device: Device = recorder.clone();
    formatter::format(&device, &ALL, &HddFormatOptions::default(), |_, _| {}).unwrap();
    assert!(
        recorder.lowest_write() >= layout::SYSTEM_EXT_OFFSET,
        "wrote at 0x{:X}",
        recorder.lowest_write()
    );
}

#[test]
fn formatting_one_partition_leaves_the_others_alone() {
    let (_, device) = drive(8 * GIB);
    formatter::format(&device, &ALL, &HddFormatOptions::default(), |_, _| {}).unwrap();
    {
        let scan = scanner::scan(device.as_ref()).unwrap();
        let content = scan.partitions.iter().find(|p| p.id() == "content").unwrap();
        let mut volume = scanner::open_partition(&device, content, true).unwrap();
        let root = volume.root();
        let file = volume.create_file(root, "keep.me").unwrap();
        volume.write(file, 0, &[0u8; 1000]).unwrap();
    }

    formatter::format(&device, &["compat"], &HddFormatOptions::default(), |_, _| {}).unwrap();

    let scan = scanner::scan(device.as_ref()).unwrap();
    let content = scan.partitions.iter().find(|p| p.id() == "content").unwrap();
    let mut check = scanner::open_partition(&device, content, false).unwrap();
    assert!(check.find("keep.me").unwrap().is_some());
}

#[test]
fn every_partition_gets_16k_clusters() {
    let (_, device) = drive(8 * GIB);
    let plan = formatter::plan(&device, &ALL, &HddFormatOptions::default()).unwrap();
    assert!(plan.iter().all(|s| s.geometry.cluster_size == 16384));
}

#[test]
fn small_partitions_use_a_16_bit_fat_and_content_a_32_bit_one() {
    let (_, device) = drive(8 * GIB);
    let plan = formatter::plan(&device, &ALL, &HddFormatOptions::default()).unwrap();
    let entry = |id: &str| {
        plan.iter()
            .find(|s| s.partition.id == id)
            .unwrap()
            .geometry
            .fat_entry_size
    };
    assert_eq!(
        (entry("sysext"), entry("sysext2"), entry("compat"), entry("content")),
        (2, 2, 2, 4)
    );
}

#[test]
fn a_drive_thats_too_small_is_rejected() {
    let (_, device) = drive(3 * GIB);
    assert!(formatter::plan(&device, &["content"], &HddFormatOptions::default()).is_err());
    assert!(formatter::plan(&device, &["compat"], &HddFormatOptions::default()).is_err());
}

#[test]
fn caches_and_nonsense_cant_be_formatted() {
    let (_, device) = drive(8 * GIB);
    assert!(formatter::plan(&device, &["syscache"], &HddFormatOptions::default()).is_err());
    assert!(formatter::plan(&device, &["nonsense"], &HddFormatOptions::default()).is_err());
}

#[test]
fn asking_for_a_partition_twice_formats_it_once() {
    let (_, device) = drive(8 * GIB);
    let plan = formatter::plan(
        &device,
        &["compat", "Compatibility", "xbox1"],
        &HddFormatOptions::default(),
    )
    .unwrap();
    assert_eq!(plan.len(), 1);
}

#[test]
fn content_can_be_made_smaller_than_the_drive() {
    let (_, device) = drive(8 * GIB);
    let options = HddFormatOptions {
        content_length: 2 * GIB,
        ..Default::default()
    };
    let plan = formatter::plan(&device, &["content"], &options).unwrap();
    assert_eq!(plan[0].partition.length, 2 * GIB);
}

#[test]
fn the_content_label_is_written() {
    let (_, device) = drive(8 * GIB);
    let options = HddFormatOptions {
        content_label: Some("Games".into()),
        ..Default::default()
    };
    formatter::format(&device, &["content"], &options, |_, _| {}).unwrap();
    let scan = scanner::scan(device.as_ref()).unwrap();
    let content = scan.partitions.iter().find(|p| p.id() == "content").unwrap();
    let mut volume = scanner::open_partition(&device, content, false).unwrap();
    assert_eq!(volume.label().unwrap().as_deref(), Some("Games"));
}

#[test]
fn the_compatibility_partition_can_be_made_in_the_original_style() {
    let (_, device) = drive(8 * GIB);
    let options = HddFormatOptions {
        compat_flavor: Flavor::Xbox,
        ..Default::default()
    };
    formatter::format(&device, &ALL, &options, |_, _| {}).unwrap();
    let scan = scanner::scan(device.as_ref()).unwrap();
    let flavor = |id: &str| scan.partitions.iter().find(|p| p.id() == id).unwrap().flavor;
    assert_eq!(flavor("compat"), Some(Flavor::Xbox));
    assert_eq!(flavor("content"), Some(Flavor::Xbox360));
}

#[test]
fn a_partition_dump_is_recognised() {
    let (_, device) = drive(64 << 20);
    crate::fatx::format(&device, 0, device.len(), &Default::default(), |_| {}).unwrap();
    let scan = scanner::scan(device.as_ref()).unwrap();
    assert_eq!(scan.kind, DriveKind::SinglePartition);
    assert_eq!(scan.partitions.len(), 1);
    assert!(scan.partitions[0].can_mount());
    let mut volume = scanner::open_partition(&device, &scan.partitions[0], false).unwrap();
    let root = volume.root();
    assert!(volume.children(root).unwrap().is_empty());
}

#[test]
fn an_empty_disk_is_unknown_but_still_offers_the_layout() {
    let (_, device) = drive(10 * GIB);
    let scan = scanner::scan(device.as_ref()).unwrap();
    assert_eq!(scan.kind, DriveKind::Unknown);
    assert!(scan.partitions.iter().any(|p| p.id() == "content" && !p.has_signature));
}

// Content's FAT size depends on how long the partition is, and the console works that out
// from the security sector. If the idea of the length is wrong the volume looks broken.
#[test]
fn content_opens_with_the_length_the_console_would_use() {
    let (memory, device) = drive(10 * GIB);
    claim(&memory, 8 * GIB);

    formatter::format(&device, &["content"], &HddFormatOptions::default(), |_, _| {}).unwrap();
    let scan = scanner::scan(device.as_ref()).unwrap();
    let content = scan.partitions.iter().find(|p| p.id() == "content").unwrap();
    assert_eq!(content.length(), 8 * GIB - layout::CONTENT_OFFSET);
    let volume = scanner::open_partition(&device, content, false).unwrap();
    assert_eq!(
        volume.geometry().data_offset,
        Geometry::compute(content.length(), 0x20).unwrap().data_offset
    );
}

#[test]
fn content_falls_back_to_the_device_length() {
    // formatted on a 10 GiB drive, but then a security sector shows up claiming 8 GiB
    let (memory, device) = drive(10 * GIB);
    formatter::format(&device, &["content"], &HddFormatOptions::default(), |_, _| {}).unwrap();
    claim(&memory, 8 * GIB);

    let scan = scanner::scan(device.as_ref()).unwrap();
    let content = scan.partitions.iter().find(|p| p.id() == "content").unwrap();
    let volume = scanner::open_partition(&device, content, false).unwrap();
    let expected = Geometry::compute(10 * GIB - layout::CONTENT_OFFSET, 0x20).unwrap();
    assert_eq!(volume.geometry().data_offset, expected.data_offset);
}

#[test]
fn scanning_never_reads_past_the_end_of_a_small_file() {
    let (_, device) = drive(100_000);
    let scan = scanner::scan(device.as_ref()).unwrap();
    assert_eq!(scan.kind, DriveKind::Unknown);
    assert!(scan.partitions.is_empty());
}

#[test]
fn fatx_style_short_names_mean_the_same_partitions() {
    for (short, id) in [
        ("x2", "content"),
        ("x1", "compat"),
        ("se1", "sysext"),
        ("se2", "sysext2"),
        ("sc", "syscache"),
        ("gc", "gamecache"),
        ("xdv", "dashboard"),
    ] {
        assert_eq!(layout::normalize(short), id, "{short}");
        // the same spellings that already worked for the long names work for these
        assert_eq!(layout::normalize(&short.to_uppercase()), id, "{short} in capitals");
        assert_eq!(layout::normalize(&format!(" {short} ")), id, "{short} with spaces");
        // and the long names go on meaning what they did
        assert_eq!(layout::normalize(id), id, "{id}");
    }
    assert_eq!(layout::normalize("S-E_1"), "sysext");
    assert_eq!(layout::normalize("something else"), "somethingelse");
}

#[test]
fn short_names_find_the_partitions_on_a_scanned_drive() {
    let (_, device) = drive(8 * GIB);
    formatter::format(&device, &ALL, &HddFormatOptions::default(), |_, _| {}).unwrap();
    let scan = scanner::scan(device.as_ref()).unwrap();
    for (short, id) in [
        ("x2", "content"),
        ("x1", "compat"),
        ("se1", "sysext"),
        ("se2", "sysext2"),
    ] {
        let found = scan
            .partitions
            .iter()
            .find(|p| p.id() == layout::normalize(short))
            .unwrap_or_else(|| panic!("{short} isn't on the drive"));
        assert_eq!(found.id(), id);
        assert!(found.can_mount(), "{short}");
    }
}

#[test]
fn the_caches_are_still_not_formattable_under_their_short_names() {
    let (_, device) = drive(8 * GIB);
    for short in ["sc", "gc"] {
        assert!(
            formatter::format(&device, &[short], &HddFormatOptions::default(), |_, _| {}).is_err(),
            "{short}"
        );
    }
}

/// Memory units and devkit drives. Where the partitions of these sit is taken from what `fatx`
/// does, so these tests only prove that the program follows that, not that a real console agrees.
mod memory_units_and_devkit_drives {
    use super::*;
    use crate::fatx::{self, FormatOptions};

    const MEMORY_UNIT: u64 = 64 << 20;
    const DATA: u64 = layout::MEMORY_UNIT_DATA_OFFSET;
    const CONSOLE_ID: u32 = layout::DEVKIT_HEADER_ID;

    fn format_at(device: &Device, offset: u64, length: u64) {
        fatx::format(device, offset, length, &FormatOptions::default(), |_| {}).unwrap();
    }

    /// Puts a file of one repeated byte on a partition and gives back its name's worth of check.
    fn mark(device: &Device, partition: &scanner::DetectedPartition, byte: u8) {
        let mut volume = scanner::open_partition(device, partition, true).unwrap();
        let root = volume.root();
        let file = volume.create_file(root, "marker.bin").unwrap();
        volume.write(file, 0, &vec![byte; 1_500_000]).unwrap();
    }

    fn marked_with(device: &Device, partition: &scanner::DetectedPartition, byte: u8) {
        let mut volume = scanner::open_partition(device, partition, false).unwrap();
        let file = volume.resolve("marker.bin").unwrap();
        let data = read_all(&mut volume, file);
        assert_eq!(data.len(), 1_500_000, "{}", partition.id());
        assert!(data.iter().all(|&b| b == byte), "{}", partition.id());
        assert_clean(&mut volume);
    }

    fn ids(scan: &scanner::DriveScan) -> Vec<&str> {
        scan.partitions.iter().map(|p| p.id()).collect()
    }

    fn mountable(scan: &scanner::DriveScan) -> Vec<&str> {
        scan.partitions
            .iter()
            .filter(|p| p.can_mount())
            .map(|p| p.id())
            .collect()
    }

    // ---- memory units ----

    fn memory_unit() -> Device {
        let (_, device) = drive(MEMORY_UNIT);
        format_at(&device, 0, DATA);
        format_at(&device, DATA, MEMORY_UNIT - DATA);
        device
    }

    #[test]
    fn a_memory_unit_has_a_system_partition_and_a_data_one() {
        let device = memory_unit();
        let scan = scanner::scan(device.as_ref()).unwrap();
        assert_eq!(scan.kind, DriveKind::MemoryUnit);
        assert_eq!(ids(&scan), ["syscache", "content"]);
        assert_eq!(mountable(&scan), ["syscache", "content"]);
        assert_eq!(scan.visible_length, MEMORY_UNIT);
        assert!(!scan.has_security_sector);

        let system = &scan.partitions[0];
        let data = &scan.partitions[1];
        assert_eq!((system.offset(), system.length()), (0, DATA));
        assert_eq!((data.offset(), data.length()), (DATA, MEMORY_UNIT - DATA));
        assert_eq!(system.spec.end(), data.offset());
        assert!(scan.partitions.iter().all(|p| p.flavor == Some(Flavor::Xbox360)));
    }

    #[test]
    fn the_two_partitions_of_a_memory_unit_dont_trample_each_other() {
        let device = memory_unit();
        let scan = scanner::scan(device.as_ref()).unwrap();
        mark(&device, &scan.partitions[0], 0x5A);
        mark(&device, &scan.partitions[1], 0xA5);

        let scan = scanner::scan(device.as_ref()).unwrap();
        assert_eq!(scan.kind, DriveKind::MemoryUnit);
        marked_with(&device, &scan.partitions[0], 0x5A);
        marked_with(&device, &scan.partitions[1], 0xA5);
    }

    #[test]
    fn the_data_partition_of_a_memory_unit_goes_by_its_short_name_too() {
        let device = memory_unit();
        let scan = scanner::scan(device.as_ref()).unwrap();
        for short in ["x2", "sc"] {
            let id = layout::normalize(short);
            assert!(scan.partitions.iter().any(|p| p.id() == id && p.can_mount()), "{short}");
        }
    }

    #[test]
    fn a_memory_unit_whose_system_partition_isnt_formatted_is_still_one() {
        let (_, device) = drive(MEMORY_UNIT);
        format_at(&device, DATA, MEMORY_UNIT - DATA);
        let scan = scanner::scan(device.as_ref()).unwrap();
        assert_eq!(scan.kind, DriveKind::MemoryUnit);
        assert_eq!(ids(&scan), ["syscache", "content"]);
        assert_eq!(mountable(&scan), ["content"]);
        assert!(!scan.partitions[0].has_signature);
    }

    #[test]
    fn a_memory_unit_size_is_rounded_down_to_whole_sectors() {
        let (_, device) = drive(MEMORY_UNIT + 300);
        format_at(&device, DATA, MEMORY_UNIT - DATA);
        let scan = scanner::scan(device.as_ref()).unwrap();
        assert_eq!(scan.kind, DriveKind::MemoryUnit);
        assert_eq!(scan.partitions[1].spec.end(), MEMORY_UNIT);
    }

    #[test]
    fn a_lone_partition_image_is_still_just_a_partition_image() {
        // as big as a memory unit, and nothing at all where a memory unit's data would start
        let (_, device) = drive(MEMORY_UNIT);
        format_at(&device, 0, MEMORY_UNIT);
        let scan = scanner::scan(device.as_ref()).unwrap();
        assert_eq!(scan.kind, DriveKind::SinglePartition);
        assert_eq!(ids(&scan), [scanner::SINGLE_PARTITION_ID]);
        assert_eq!(scan.partitions[0].length(), MEMORY_UNIT);

        // the same goes for one that's only as big as a memory unit's system partition
        let (_, small) = drive(DATA);
        format_at(&small, 0, DATA);
        assert_eq!(scanner::scan(small.as_ref()).unwrap().kind, DriveKind::SinglePartition);
    }

    #[test]
    fn a_blank_device_is_not_taken_for_a_memory_unit_or_a_devkit() {
        for length in [MEMORY_UNIT, 4 * GIB] {
            let (_, device) = drive(length);
            let scan = scanner::scan(device.as_ref()).unwrap();
            assert_eq!(scan.kind, DriveKind::Unknown, "{length}");
            assert!(mountable(&scan).is_empty());
        }
    }

    // ---- devkit drives ----

    const DEVKIT: u64 = 4 * GIB;
    /// where `fatx` puts a devkit drive's two partitions when it makes one
    const FATX_DASHBOARD: (u64, u64) = (0x005B_3000, 0x0008_0000);
    const FATX_DATA_START: u64 = 0x0063_3000;

    fn fatx_data_length(total: u64) -> u64 {
        (total - 0xC660_0000) >> 9
    }

    /// Writes a devkit header: id, a word nobody uses, then the data partition and the
    /// dashboard, as (start, length) in sectors.
    fn write_header(device: &Device, id: u32, data: (u64, u64), dashboard: (u64, u64)) {
        let mut raw = [0u8; 24];
        raw[0..4].copy_from_slice(&id.to_be_bytes());
        raw[8..12].copy_from_slice(&(data.0 as u32).to_be_bytes());
        raw[12..16].copy_from_slice(&(data.1 as u32).to_be_bytes());
        raw[16..20].copy_from_slice(&(dashboard.0 as u32).to_be_bytes());
        raw[20..24].copy_from_slice(&(dashboard.1 as u32).to_be_bytes());
        device.write_at(0, &raw).unwrap();
    }

    fn fatx_style_header(device: &Device, id: u32) {
        write_header(
            device,
            id,
            (FATX_DATA_START, fatx_data_length(device.len())),
            FATX_DASHBOARD,
        );
    }

    fn devkit() -> Device {
        let (_, device) = drive(DEVKIT);
        fatx_style_header(&device, CONSOLE_ID);
        format_at(&device, FATX_DASHBOARD.0 * 512, FATX_DASHBOARD.1 * 512);
        format_at(&device, FATX_DATA_START * 512, fatx_data_length(DEVKIT) * 512);
        device
    }

    #[test]
    fn a_devkit_drive_is_found_by_its_header() {
        let device = devkit();
        let scan = scanner::scan(device.as_ref()).unwrap();
        assert_eq!(scan.kind, DriveKind::Devkit);
        // in the order they sit on the drive, not the order the header lists them
        assert_eq!(ids(&scan), ["dashboard", "content"]);
        assert_eq!(mountable(&scan), ["dashboard", "content"]);
        assert_eq!(scan.visible_length, DEVKIT);
        assert!(!scan.has_security_sector);

        let dashboard = &scan.partitions[0];
        let data = &scan.partitions[1];
        assert_eq!((dashboard.offset(), dashboard.length()), (0xB660_0000, 0x1000_0000));
        assert_eq!((data.offset(), data.length()), (0xC660_0000, DEVKIT - 0xC660_0000));
        assert!(dashboard.spec.end() <= data.offset());
        assert!(scan.partitions.iter().all(|p| p.flavor == Some(Flavor::Xbox360)));
    }

    #[test]
    fn the_two_partitions_of_a_devkit_drive_dont_trample_each_other() {
        let device = devkit();
        let scan = scanner::scan(device.as_ref()).unwrap();
        mark(&device, &scan.partitions[0], 0x11);
        mark(&device, &scan.partitions[1], 0x22);

        let scan = scanner::scan(device.as_ref()).unwrap();
        assert_eq!(scan.kind, DriveKind::Devkit);
        marked_with(&device, &scan.partitions[0], 0x11);
        marked_with(&device, &scan.partitions[1], 0x22);
        // the header is still what it was
        let again = layout::read_devkit_header(device.as_ref()).unwrap().unwrap();
        assert_eq!(again.id, CONSOLE_ID);
    }

    #[test]
    fn the_header_decides_where_the_partitions_are() {
        let (_, device) = drive(2 * GIB);
        // not where `fatx` would put them, and the data partition is the one that comes first
        write_header(
            &device,
            CONSOLE_ID,
            (0x0010_0000, 0x0004_0000),
            (0x0030_0000, 0x0002_0000),
        );
        format_at(&device, 0x0010_0000 * 512, 0x0004_0000 * 512);
        format_at(&device, 0x0030_0000 * 512, 0x0002_0000 * 512);

        let scan = scanner::scan(device.as_ref()).unwrap();
        assert_eq!(scan.kind, DriveKind::Devkit);
        assert_eq!(ids(&scan), ["content", "dashboard"]);
        assert_eq!(scan.partitions[0].offset(), 0x0010_0000 * 512);
        assert_eq!(scan.partitions[0].length(), 0x0004_0000 * 512);
        assert_eq!(scan.partitions[1].offset(), 0x0030_0000 * 512);
        assert_eq!(scan.partitions[1].length(), 0x0002_0000 * 512);
        assert_eq!(mountable(&scan), ["content", "dashboard"]);
    }

    #[test]
    fn a_devkit_drive_with_nothing_formatted_is_still_a_devkit_drive() {
        let (_, device) = drive(DEVKIT);
        fatx_style_header(&device, CONSOLE_ID);
        let scan = scanner::scan(device.as_ref()).unwrap();
        assert_eq!(scan.kind, DriveKind::Devkit);
        assert_eq!(ids(&scan), ["dashboard", "content"]);
        assert!(mountable(&scan).is_empty());
        assert!(scan.partitions.iter().all(|p| !p.has_signature));
    }

    #[test]
    fn a_header_with_another_id_needs_a_partition_behind_it() {
        let (_, device) = drive(DEVKIT);
        fatx_style_header(&device, 0x1234_5678);
        // it points at places that are empty: random data could look like this
        assert_eq!(scanner::scan(device.as_ref()).unwrap().kind, DriveKind::Unknown);

        // once one of them holds a volume, the header is believed
        format_at(&device, FATX_DATA_START * 512, fatx_data_length(DEVKIT) * 512);
        let scan = scanner::scan(device.as_ref()).unwrap();
        assert_eq!(scan.kind, DriveKind::Devkit);
        assert_eq!(mountable(&scan), ["content"]);
    }

    #[test]
    fn a_header_that_makes_no_sense_is_ignored() {
        let (_, device) = drive(DEVKIT);
        // both partitions start past the end of the drive
        write_header(&device, CONSOLE_ID, (0x0200_0000, 0x1000), (0x0300_0000, 0x1000));
        assert_eq!(scanner::scan(device.as_ref()).unwrap().kind, DriveKind::Unknown);

        // one starts on the header's own sector, the other is empty
        write_header(&device, CONSOLE_ID, (0, 0x1000), (0x1000, 0));
        assert_eq!(scanner::scan(device.as_ref()).unwrap().kind, DriveKind::Unknown);

        // two partitions that overlap
        write_header(&device, CONSOLE_ID, (0x1000, 0x2000), (0x2000, 0x2000));
        assert_eq!(scanner::scan(device.as_ref()).unwrap().kind, DriveKind::Unknown);
    }

    #[test]
    fn a_partition_that_doesnt_fit_is_left_out_not_cut_short() {
        // a dump that stops before the end of the data partition its header describes
        let (_, device) = drive(0xD000_0000);
        fatx_style_header(&device, CONSOLE_ID);
        write_header(&device, CONSOLE_ID, (FATX_DATA_START, 0x0100_0000), FATX_DASHBOARD);
        format_at(&device, FATX_DASHBOARD.0 * 512, FATX_DASHBOARD.1 * 512);
        let scan = scanner::scan(device.as_ref()).unwrap();
        assert_eq!(scan.kind, DriveKind::Devkit);
        assert_eq!(ids(&scan), ["dashboard"]);
    }

    #[test]
    fn a_devkit_whose_partition_is_where_a_usb_drive_keeps_its_content_is_still_a_devkit() {
        // 0x100000 sectors is 512 MiB, which is where the content of a USB drive's files starts, and
        // the header of this drive points at a volume there and at a dashboard
        let (_, device) = drive(2 * GIB);
        write_header(
            &device,
            CONSOLE_ID,
            (0x0010_0000, 0x0004_0000),
            (0x0030_0000, 0x0002_0000),
        );
        format_at(&device, 0x0010_0000 * 512, 0x0004_0000 * 512);
        let scan = scanner::scan(device.as_ref()).unwrap();
        assert_eq!(scan.kind, DriveKind::Devkit);
        assert_eq!(ids(&scan), ["content", "dashboard"]);
        assert_eq!(mountable(&scan), ["content"]);

        // the same volume with no header that points at it is a USB drive's content
        let (_, bare) = drive(2 * GIB);
        format_at(&bare, 0x2000_0000, 0x0004_0000 * 512);
        assert_eq!(scanner::scan(bare.as_ref()).unwrap().kind, DriveKind::UsbDrive);
    }

    #[test]
    fn a_hard_drive_is_never_taken_for_a_devkit_drive() {
        let (_, device) = drive(8 * GIB);
        formatter::format(&device, &ALL, &HddFormatOptions::default(), |_, _| {}).unwrap();
        // a first sector that looks like a devkit header, pointing at places inside the drive
        write_header(
            &device,
            CONSOLE_ID,
            (0x0100_0000, 0x0010_0000),
            (0x0200_0000, 0x0010_0000),
        );
        let scan = scanner::scan(device.as_ref()).unwrap();
        assert_eq!(scan.kind, DriveKind::Xbox360Drive);
        assert_eq!(mountable(&scan), ALL);
    }

    #[test]
    fn the_content_of_a_devkit_drive_goes_by_its_short_name_too() {
        let device = devkit();
        let scan = scanner::scan(device.as_ref()).unwrap();
        for (short, id) in [("x2", "content"), ("xdv", "dashboard")] {
            let found = scan
                .partitions
                .iter()
                .find(|p| p.id() == layout::normalize(short))
                .unwrap();
            assert_eq!(found.id(), id);
            assert!(found.can_mount());
        }
    }

    #[test]
    fn reading_a_header_off_a_tiny_device_is_not_an_error() {
        for length in [0, 16, 511] {
            let device = MemoryDevice::new(length);
            assert!(layout::read_devkit_header(&device).unwrap().is_none(), "{length}");
            assert_eq!(scanner::scan(&device).unwrap().kind, DriveKind::Unknown, "{length}");
        }
    }
}

/// The drive that a USB stick's files make. Where its partitions are comes from `fatx`, so what
/// these prove is that the program follows that, and a stick that was made by a console is what
/// shows whether it is right.
mod usb_drives {
    use super::*;
    use crate::fatx::{self, FormatOptions};
    use crate::usb::UsbDataDevice;
    use crate::usb::tests::fake_stick;

    const MIB: u64 = 1 << 20;
    const CONTENT: u64 = layout::USB_CONTENT_OFFSET;

    /// A stick as long as 580 MiB, so that its content partition is 68 MiB.
    fn stick() -> tempfile::TempDir {
        fake_stick([MIB, MIB], &[256 * MIB, 256 * MIB, 66 * MIB])
    }

    fn open(dir: &tempfile::TempDir, writable: bool) -> Device {
        Arc::new(UsbDataDevice::open(dir.path(), writable).unwrap())
    }

    fn format_at(device: &Device, offset: u64, length: u64) {
        fatx::format(device, offset, length, &FormatOptions::default(), |_| {}).unwrap();
    }

    fn ids(scan: &scanner::DriveScan) -> Vec<&str> {
        scan.partitions.iter().map(|p| p.id()).collect()
    }

    fn mountable(scan: &scanner::DriveScan) -> Vec<&str> {
        scan.partitions
            .iter()
            .filter(|p| p.can_mount())
            .map(|p| p.id())
            .collect()
    }

    /// The content partition formatted, which is how a stick that a console set up looks.
    fn formatted_stick() -> tempfile::TempDir {
        let dir = stick();
        let device = open(&dir, true);
        format_at(&device, CONTENT, device.len() - CONTENT);
        device.flush().unwrap();
        dir
    }

    #[test]
    fn a_stick_with_a_formatted_content_partition_is_found_and_works() {
        let dir = formatted_stick();
        let device = open(&dir, true);
        assert_eq!(device.len(), 580 * MIB);
        let scan = scanner::scan(device.as_ref()).unwrap();
        assert_eq!(scan.kind, DriveKind::UsbDrive);
        assert_eq!(ids(&scan), ["content"]);
        assert_eq!(mountable(&scan), ["content"]);
        let content = &scan.partitions[0];
        assert_eq!((content.offset(), content.length()), (CONTENT, 68 * MIB));
        assert_eq!(content.flavor, Some(Flavor::Xbox360));
        assert!(!scan.has_security_sector);

        let mut volume = scanner::open_partition(&device, content, true).unwrap();
        let root = volume.root();
        let file = volume.create_file(root, "save.bin").unwrap();
        let data = random_bytes(3_000_000, 5);
        volume.write(file, 0, &data).unwrap();
        volume.close().unwrap();
        drop(device);

        // opened again from the files, it is all there
        let device = open(&dir, false);
        let scan = scanner::scan(device.as_ref()).unwrap();
        assert_eq!(scan.kind, DriveKind::UsbDrive);
        let mut volume = scanner::open_partition(&device, &scan.partitions[0], false).unwrap();
        let file = volume.resolve("save.bin").unwrap();
        assert!(read_all(&mut volume, file) == data);
        assert_clean(&mut volume);
    }

    #[test]
    fn what_a_partition_holds_ends_up_in_the_data_files_where_the_offsets_say() {
        let dir = formatted_stick();
        // Data0000 and Data0001 are 1 MiB each, so Data0002 covers 2 to 258 MiB, and Data0003 covers
        // 258 to 514 MiB. The content partition starts at 512 MiB, which is 254 MiB into Data0003.
        let folder = dir.path().join(crate::usb::FOLDER);
        let signature_in = |name: &str, at: u64| {
            let file = std::fs::File::open(folder.join(name)).unwrap();
            let mut sig = [0u8; 4];
            crate::device::read_exact_at(&file, &mut sig, at).unwrap();
            sig
        };
        assert_eq!(&signature_in("Data0003", CONTENT - 258 * MIB), b"XTAF");
        // the same place in the neighbours isn't it
        assert_ne!(&signature_in("Data0002", CONTENT - 258 * MIB), b"XTAF");
        assert_ne!(&signature_in("Data0004", 0), b"XTAF");
    }

    #[test]
    fn every_partition_a_stick_can_have_is_found_where_its_offset_is() {
        let dir = stick();
        let device = open(&dir, true);
        for spec in layout::usb_partitions(device.len()) {
            format_at(&device, spec.offset, spec.length);
        }
        let scan = scanner::scan(device.as_ref()).unwrap();
        assert_eq!(scan.kind, DriveKind::UsbDrive);
        assert_eq!(ids(&scan), ["syscache", "sysext", "sysext2", "content"]);
        assert_eq!(mountable(&scan), ["syscache", "sysext", "sysext2", "content"]);
        let offsets: Vec<u64> = scan.partitions.iter().map(|p| p.offset()).collect();
        assert_eq!(offsets, [0x0800_0400, 0x0811_5200, 0x1200_0400, 0x2000_0000]);
        // none of them runs into the next
        for pair in scan.partitions.windows(2) {
            assert!(
                pair[0].spec.end() <= pair[1].offset(),
                "{} and {}",
                pair[0].id(),
                pair[1].id()
            );
        }
        // and each one holds what is put in it and no other
        for (n, partition) in scan.partitions.iter().enumerate() {
            let mut volume = scanner::open_partition(&device, partition, true).unwrap();
            let root = volume.root();
            let file = volume.create_file(root, "own.bin").unwrap();
            volume.write(file, 0, &vec![n as u8 + 1; 20_000]).unwrap();
            volume.close().unwrap();
        }
        for (n, partition) in scan.partitions.iter().enumerate() {
            let mut volume = scanner::open_partition(&device, partition, false).unwrap();
            let file = volume.resolve("own.bin").unwrap();
            assert!(
                read_all(&mut volume, file) == vec![n as u8 + 1; 20_000],
                "{}",
                partition.id()
            );
            assert_clean(&mut volume);
        }
    }

    #[test]
    fn a_stick_whose_content_isnt_formatted_is_still_one_when_another_partition_is() {
        let dir = stick();
        let device = open(&dir, true);
        let ext = layout::usb_partitions(device.len())[1].clone();
        assert_eq!(ext.id, "sysext");
        format_at(&device, ext.offset, ext.length);
        let scan = scanner::scan(device.as_ref()).unwrap();
        assert_eq!(scan.kind, DriveKind::UsbDrive);
        // the content partition is listed even though there's nothing in it yet
        assert_eq!(ids(&scan), ["sysext", "content"]);
        assert_eq!(mountable(&scan), ["sysext"]);
    }

    #[test]
    fn a_stick_with_nothing_formatted_in_it_isnt_known_to_be_one() {
        let dir = stick();
        let device = open(&dir, false);
        let scan = scanner::scan(device.as_ref()).unwrap();
        assert_eq!(scan.kind, DriveKind::Unknown);
        assert!(mountable(&scan).is_empty());
    }

    #[test]
    fn a_stick_that_is_too_small_for_a_partition_doesnt_list_it() {
        // 256 MiB: room for the system cache and nothing more, and the content would start past the end
        let small = layout::usb_partitions(256 * MIB);
        assert_eq!(small.iter().map(|s| s.id).collect::<Vec<_>>(), ["syscache"]);
        // exactly where the content starts, with nothing for it
        assert!(layout::usb_partitions(CONTENT).iter().all(|s| s.id != "content"));
        assert_eq!(layout::usb_partitions(CONTENT + 512).last().unwrap().length, 512);
        assert!(layout::usb_partitions(0).is_empty());
    }

    #[test]
    fn a_dump_of_a_stick_is_recognised_as_well_as_the_stick() {
        // what a backup of the drive would be: the same bytes in one file
        let dir = formatted_stick();
        let device = open(&dir, false);
        let copy = MemoryDevice::new(device.len());
        let mut chunk = vec![0u8; MIB as usize];
        for at in (0..device.len()).step_by(MIB as usize) {
            device.read_at(at, &mut chunk).unwrap();
            copy.write_at(at, &chunk).unwrap();
        }
        let scan = scanner::scan(&copy).unwrap();
        assert_eq!(scan.kind, DriveKind::UsbDrive);
        assert_eq!(ids(&scan), ["content"]);
    }

    #[test]
    fn finding_volumes_lists_the_signatures_wherever_they_are_and_says_how_far_it_is() {
        let dir = stick();
        let device = open(&dir, true);
        let ext = layout::usb_partitions(device.len())[1].clone();
        format_at(&device, ext.offset, ext.length);
        format_at(&device, CONTENT, device.len() - CONTENT);
        let mut last = (0, 0);
        let found = scanner::find_volumes(device.as_ref(), |done, total| {
            assert!(done > last.0, "it went backwards");
            last = (done, total);
        })
        .unwrap();
        assert_eq!(found, [(ext.offset, Flavor::Xbox360), (CONTENT, Flavor::Xbox360)]);
        assert_eq!(last, (580 * MIB, 580 * MIB));

        // on anything else too, at any sector, and the other kind of volume
        let plain = MemoryDevice::new(5 * MIB + 100);
        plain.write_at(5 * 512, b"XTAF").unwrap();
        plain.write_at(3 * MIB + 77 * 512, b"FATX").unwrap();
        // not on a sector's start, so not a volume
        plain.write_at(9 * 512 + 3, b"XTAF").unwrap();
        let found = scanner::find_volumes(&plain, |_, _| {}).unwrap();
        assert_eq!(found, [(5 * 512, Flavor::Xbox360), (3 * MIB + 77 * 512, Flavor::Xbox)]);
    }
}
