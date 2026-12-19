//! What changes when a drive is addressed in sectors of 4096 bytes instead of 512, as some USB
//! adapters present it. Everything here goes through a disk that refuses any access that isn't
//! whole sectors at whole sector offsets, the way a raw disk does.

use std::io;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::backup::{self, BackupOptions, RestoreOptions};
use crate::copy::{Cancel, NoProgress};
use crate::device::{BlockDevice, Device, MemoryDevice};
use crate::fatx::{self, FatxVolume, Flavor, FormatOptions};
use crate::overlay::OverlayDevice;
use crate::testing::*;
use crate::xbox360::formatter::{self, HddFormatOptions};
use crate::xbox360::scanner;

const GIB: u64 = 1 << 30;

fn read_everything(device: &dyn BlockDevice) -> Vec<u8> {
    let mut all = vec![0u8; device.len() as usize];
    device.read_at(0, &mut all).unwrap();
    all
}

/// A console drive formatted and filled with the same things, on whichever way of addressing it.
fn filled_drive(device: &Device) {
    formatter::format(
        device,
        &["sysext", "sysext2", "compat", "content"],
        &HddFormatOptions::default(),
        |_, _| {},
    )
    .unwrap();
    let scan = scanner::scan(device.as_ref()).unwrap();
    let content = scan.partitions.iter().find(|p| p.id() == "content").unwrap();
    let mut volume = scanner::open_partition(device, content, true).unwrap();
    let root = volume.root();
    let games = volume.create_directory(root, "Games").unwrap();
    for n in 0..5u64 {
        let file = volume.create_file(games, &format!("file{n}.bin")).unwrap();
        volume
            .write(file, 0, &random_bytes(30_000 + 20_000 * n as usize, 100 + n))
            .unwrap();
    }
    // a size that isn't a multiple of any sector, and a small write into the middle of a file
    let odd = volume.create_file(root, "odd.bin").unwrap();
    volume.write(odd, 0, &random_bytes(123_457, 7)).unwrap();
    volume.write(odd, 50_001, b"patched").unwrap();
    volume.flush().unwrap();
}

#[test]
fn any_access_to_a_4096_byte_disk_matches_a_plain_one() {
    let (disk, strict) = drive_with_sectors(8 << 20, 4096);
    let plain = MemoryDevice::new(8 << 20);
    let mut rng = Rng::new(11);
    for round in 0..400 {
        let total = 8usize << 20;
        let offset = rng.below(total);
        let len = 1 + rng.below((total - offset).min(20_000));
        if round % 3 == 0 {
            let mut a = vec![0u8; len];
            let mut b = vec![0u8; len];
            disk.read_at(offset as u64, &mut a).unwrap();
            plain.read_at(offset as u64, &mut b).unwrap();
            assert!(a == b, "round {round}: a read of {len} bytes at {offset} differs");
        } else {
            let data = random_bytes(len, round as u64);
            disk.write_at(offset as u64, &data).unwrap();
            plain.write_at(offset as u64, &data).unwrap();
        }
    }
    // the last bytes of the disk, which are in the last sector
    disk.write_at((8 << 20) - 3, b"end").unwrap();
    plain.write_at((8 << 20) - 3, b"end").unwrap();
    assert!(read_everything(disk.as_ref()) == read_everything(&plain));
    assert_eq!(strict.misaligned.load(Ordering::SeqCst), 0);
    assert_eq!(disk.sector_size(), 4096);
}

#[test]
fn a_console_drive_holds_the_same_things_whichever_way_it_is_addressed() {
    let (four_k, strict) = drive_with_sectors(6 * GIB, 4096);
    let (plain, _) = drive_with_sectors(6 * GIB, 512);
    filled_drive(&four_k);
    filled_drive(&plain);

    // the partitions are found in the same places, with the same file systems
    let on_four_k = scanner::scan(four_k.as_ref()).unwrap();
    let on_plain = scanner::scan(plain.as_ref()).unwrap();
    let layout = |scan: &scanner::DriveScan| {
        scan.partitions
            .iter()
            .map(|p| (p.id().to_string(), p.offset(), p.length(), p.has_signature))
            .collect::<Vec<_>>()
    };
    assert_eq!(layout(&on_four_k), layout(&on_plain));
    for id in ["sysext", "sysext2", "compat", "content"] {
        let partition = on_four_k.partitions.iter().find(|p| p.id() == id).unwrap();
        assert!(partition.has_signature, "{id} was formatted and isn't found");
    }

    // what is in each partition is the same, however the drive is addressed
    for id in ["sysext", "sysext2", "compat", "content"] {
        let mut a = scanner::open_partition(
            &four_k,
            on_four_k.partitions.iter().find(|p| p.id() == id).unwrap(),
            false,
        )
        .unwrap();
        let mut b = scanner::open_partition(
            &plain,
            on_plain.partitions.iter().find(|p| p.id() == id).unwrap(),
            false,
        )
        .unwrap();
        assert_eq!(a.geometry().cluster_size, b.geometry().cluster_size, "{id}");
        assert_eq!(tree(&mut a), tree(&mut b), "{id} holds different things");
        assert_eq!(a.check(false, |_| {}).unwrap().errors(), 0, "{id}");
    }

    // a drive made with 512-byte sectors, copied over as it is, is read the same through 4096: what
    // a console wrote reads the same when an adapter shows the drive in bigger sectors
    let (copy, copy_strict) = drive_with_sectors(6 * GIB, 4096);
    let mut windows = vec![(0u64, 4u64 << 20)];
    windows.extend(
        on_plain
            .partitions
            .iter()
            .map(|p| (p.offset(), (16u64 << 20).min(p.length()))),
    );
    for (offset, length) in windows {
        let mut bytes = vec![0u8; length as usize];
        plain.read_at(offset, &mut bytes).unwrap();
        copy.write_at(offset, &bytes).unwrap();
    }
    let on_copy = scanner::scan(copy.as_ref()).unwrap();
    assert_eq!(layout(&on_copy), layout(&on_plain));
    let content_of = |scan: &scanner::DriveScan| scan.partitions.iter().find(|p| p.id() == "content").unwrap().clone();
    let mut from_copy = scanner::open_partition(&copy, &content_of(&on_copy), false).unwrap();
    let mut from_plain = scanner::open_partition(&plain, &content_of(&on_plain), false).unwrap();
    assert_eq!(tree(&mut from_copy), tree(&mut from_plain));
    assert_eq!(copy_strict.misaligned.load(Ordering::SeqCst), 0);

    // what is in it reads back and checks out
    let content = on_four_k.partitions.iter().find(|p| p.id() == "content").unwrap();
    let mut volume = scanner::open_partition(&four_k, content, false).unwrap();
    let odd = volume.find("\\odd.bin").unwrap().unwrap();
    let mut expected = random_bytes(123_457, 7);
    expected[50_001..50_008].copy_from_slice(b"patched");
    assert!(read_all(&mut volume, odd) == expected);
    assert_eq!(volume.check(false, |_| {}).unwrap().errors(), 0);
    assert_eq!(strict.misaligned.load(Ordering::SeqCst), 0);
}

/// Every file and folder of a volume with what is in the files, in the same order.
fn tree(volume: &mut crate::fatx::FatxVolume) -> Vec<(String, u64, bool, Vec<u8>)> {
    fn walk(
        volume: &mut crate::fatx::FatxVolume,
        parent: crate::fatx::NodeId,
        out: &mut Vec<(String, u64, bool, Vec<u8>)>,
    ) {
        for info in volume.children(parent).unwrap() {
            let content = if info.is_directory {
                Vec::new()
            } else {
                read_all(volume, info.id)
            };
            out.push((info.path.clone(), info.size, info.is_directory, content));
            if info.is_directory {
                walk(volume, info.id, out);
            }
        }
    }
    let mut out = Vec::new();
    let root = volume.root();
    walk(volume, root, &mut out);
    out.sort();
    out
}

#[test]
fn a_backup_goes_between_drives_addressed_differently() {
    let dir = tempfile::tempdir().unwrap();
    let length = 32 << 20;
    let (four_k, strict) = drive_with_sectors(length, 4096);
    // data here and there, some of it not in whole sectors
    for (offset, count, seed) in [
        (0u64, 700_000usize, 1u64),
        (5_000_003, 90_001, 2),
        (20 << 20, 1_000_000, 3),
        (length - 5, 5, 4),
    ] {
        four_k.write_at(offset, &random_bytes(count, seed)).unwrap();
    }

    let path = dir.path().join("saved.img");
    let done = backup::create(
        four_k.as_ref(),
        &path,
        &BackupOptions::default(),
        &mut NoProgress,
        &Cancel::new(),
    )
    .unwrap();
    assert!(done.verified && done.unreadable_ranges == 0);

    // onto another 4096 drive, and onto a 512 one: the same bytes either way
    let (other_four_k, other_strict) = drive_with_sectors(length, 4096);
    let (plain, _) = drive_with_sectors(length, 512);
    for target in [&other_four_k, &plain] {
        let restored = backup::restore(
            &path,
            target.as_ref(),
            RestoreOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();
        assert!(restored.verified);
        assert!(read_everything(target.as_ref()) == read_everything(four_k.as_ref()));
    }
    assert_eq!(strict.misaligned.load(Ordering::SeqCst), 0);
    assert_eq!(other_strict.misaligned.load(Ordering::SeqCst), 0);
}

#[test]
fn a_backup_that_ends_inside_a_sector_restores_onto_a_bigger_4096_disk() {
    let dir = tempfile::tempdir().unwrap();
    // 512-byte sectors all the way, so the length isn't whole 4096-byte sectors
    let source = MemoryDevice::new(8_000_512);
    source.write_at(0, &random_bytes(8_000_512, 5)).unwrap();
    let path = dir.path().join("saved.img");
    backup::create(
        &source,
        &path,
        &BackupOptions::default(),
        &mut NoProgress,
        &Cancel::new(),
    )
    .unwrap();

    let (target, strict) = drive_with_sectors(8_003_584, 4096);
    let restored = backup::restore(
        &path,
        target.as_ref(),
        RestoreOptions::default(),
        &mut NoProgress,
        &Cancel::new(),
    )
    .unwrap();
    assert!(restored.verified);
    let all = read_everything(target.as_ref());
    assert!(all[..8_000_512] == read_everything(&source)[..]);
    // the rest of the last sector is untouched
    assert!(all[8_000_512..].iter().all(|b| *b == 0));
    assert_eq!(strict.misaligned.load(Ordering::SeqCst), 0);
}

#[test]
fn changes_kept_for_a_4096_byte_disk_are_applied_to_it() {
    let (disk, strict) = drive_with_sectors(1 << 20, 4096);
    let initial = random_bytes(1 << 20, 9);
    disk.write_at(0, &initial).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("changes.fxdiff");

    let overlay = OverlayDevice::open_with_identity(disk.clone(), &path, "four-k").unwrap();
    // small, unaligned writes: how a file system changes a drive
    overlay.write_at(100, b"hello").unwrap();
    overlay.write_at(4090, b"across a sector").unwrap();
    overlay.write_at((1 << 20) - 6, b"the end").unwrap_err();
    overlay.write_at((1 << 20) - 7, b"the end").unwrap();
    overlay.flush().unwrap();
    // nothing reached the disk
    assert!(read_everything(disk.as_ref()) == initial);

    let reopened = OverlayDevice::open_read_only_with_identity(disk.clone(), &path, "four-k").unwrap();
    assert_eq!(reopened.sector_size(), 4096);
    reopened.apply_to(disk.as_ref()).unwrap();
    let mut expected = initial;
    expected[100..105].copy_from_slice(b"hello");
    expected[4090..4105].copy_from_slice(b"across a sector");
    expected[(1 << 20) - 7..].copy_from_slice(b"the end");
    assert!(read_everything(disk.as_ref()) == expected);
    assert_eq!(strict.misaligned.load(Ordering::SeqCst), 0);
}

/// What a drive that is failing does: reads that touch some bytes don't come back.
struct Unreadable {
    inner: Device,
    from: u64,
    to: u64,
}

impl BlockDevice for Unreadable {
    fn name(&self) -> &str {
        self.inner.name()
    }
    fn len(&self) -> u64 {
        self.inner.len()
    }
    fn sector_size(&self) -> u32 {
        self.inner.sector_size()
    }
    fn can_write(&self) -> bool {
        self.inner.can_write()
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        if offset < self.to && offset + buf.len() as u64 > self.from {
            return Err(io::Error::other("simulated unreadable sector"));
        }
        self.inner.read_at(offset, buf)
    }
    fn write_at(&self, offset: u64, data: &[u8]) -> io::Result<()> {
        self.inner.write_at(offset, data)
    }
    fn flush(&self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[test]
fn a_tolerant_backup_of_a_4096_drive_loses_whole_sectors_and_keeps_the_rest() {
    let length = 16u64 << 20;
    let (disk, strict) = drive_with_sectors(length, 4096);
    let data = random_bytes(length as usize, 77);
    disk.write_at(0, &data).unwrap();
    // two sectors in a row that don't read, in the middle of a part that is read in one go
    let (from, to) = ((5u64 << 20) + 3 * 4096, (5u64 << 20) + 5 * 4096);
    let failing: Device = Arc::new(Unreadable {
        inner: disk.clone(),
        from,
        to,
    });

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("failing.img");
    let options = BackupOptions {
        tolerate_read_errors: true,
        ..Default::default()
    };
    let done = backup::create(failing.as_ref(), &path, &options, &mut NoProgress, &Cancel::new()).unwrap();
    // what is lost is those sectors and nothing around them
    assert_eq!(done.unreadable_bytes, to - from);
    assert!(done.unreadable_ranges >= 1);
    assert!(backup::bad_sectors_path(&path).exists());

    // it is only restored when that is asked for, and then onto either kind of drive, with the
    // lost sectors as zeroes and every other byte as it was
    let mut expected = data.clone();
    expected[from as usize..to as usize].fill(0);
    let (four_k, four_k_strict) = drive_with_sectors(length, 4096);
    let (plain, _) = drive_with_sectors(length, 512);
    for target in [&four_k, &plain] {
        let refused = backup::restore(
            &path,
            target.as_ref(),
            RestoreOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        );
        assert!(refused.is_err());
        let restored = backup::restore(
            &path,
            target.as_ref(),
            RestoreOptions {
                allow_incomplete: true,
                ..Default::default()
            },
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();
        assert!(restored.verified);
        assert!(read_everything(target.as_ref()) == expected);
    }
    assert_eq!(strict.misaligned.load(Ordering::SeqCst), 0);
    assert_eq!(four_k_strict.misaligned.load(Ordering::SeqCst), 0);
}

/// What `put` is given: folders and files whose sizes fall on both sides of a sector.
fn host_tree() -> Vec<(String, Vec<u8>)> {
    let sizes = [
        0usize, 1, 511, 512, 513, 4095, 4096, 4097, 16_383, 16_384, 16_385, 100_000, 333_333,
    ];
    let folders = ["Games", "Content", "Content\\0000000000000000"];
    sizes
        .iter()
        .enumerate()
        .map(|(n, size)| {
            (
                format!("{}\\file{n:02}.bin", folders[n % 3]),
                random_bytes(*size, 200 + n as u64),
            )
        })
        .collect()
}

/// Puts a file where `path` says, making the folders on the way, and writing it in pieces that
/// don't line up with anything, as copying from another drive does.
fn put_one(volume: &mut FatxVolume, path: &str, data: &[u8]) {
    let parts: Vec<&str> = path.split('\\').collect();
    let mut parent = volume.root();
    let mut so_far = String::new();
    for folder in &parts[..parts.len() - 1] {
        so_far.push('\\');
        so_far.push_str(folder);
        parent = match volume.find(&so_far).unwrap() {
            Some(existing) => existing,
            None => volume.create_directory(parent, folder).unwrap(),
        };
    }
    let file = volume.create_file(parent, parts[parts.len() - 1]).unwrap();
    for (n, piece) in data.chunks(70_001).enumerate() {
        volume.write(file, (n * 70_001) as u64, piece).unwrap();
    }
}

/// Reads a file the ways `get` does: all of it, 512 bytes at a time as it does when the drive
/// is failing, and in pieces that start in the middle of sectors.
fn get_every_way(volume: &mut FatxVolume, path: &str, data: &[u8]) {
    let file = volume
        .find(&format!("\\{path}"))
        .unwrap()
        .unwrap_or_else(|| panic!("{path} isn't there"));
    assert!(read_all(volume, file) == data, "{path}: all at once");
    for (what, step) in [("512 at a time", 512usize), ("in pieces of 3001", 3001)] {
        let mut got = Vec::new();
        let mut buf = vec![0u8; step];
        while got.len() < data.len() {
            let n = volume.read(file, got.len() as u64, &mut buf).unwrap();
            assert!(n > 0, "{path}: nothing came back at {}", got.len());
            got.extend_from_slice(&buf[..n]);
        }
        assert!(got == data, "{path}: {what}");
    }
}

/// A FATX drive that gets files put on it, one that goes on to have some taken away, moved and
/// put in their place, and then read back from a volume opened from scratch, as `put --verify`
/// does. What it ends up holding and how many accesses reached it misaligned.
#[allow(clippy::type_complexity)]
fn put_and_get_on(sector: u32) -> (Vec<(String, u64, bool, Vec<u8>)>, usize) {
    let length = 64u64 << 20;
    let (device, strict) = drive_with_sectors(length, sector);
    fatx::format(
        &device,
        0,
        length,
        &FormatOptions {
            flavor: Flavor::Xbox360,
            sectors_per_cluster: 32,
            volume_id: Some(0x1234_ABCD),
            label: None,
        },
        |_| {},
    )
    .unwrap();

    let mut source = host_tree();
    {
        let mut volume = FatxVolume::open(device.clone(), true).unwrap();
        volume.scan_free_space(|_| {}).unwrap();
        for (path, data) in &source {
            put_one(&mut volume, path, data);
        }
        volume.close().unwrap();
    }
    {
        // one taken away, one moved into another folder, and a new one that takes the room
        let mut volume = FatxVolume::open(device.clone(), true).unwrap();
        volume.scan_free_space(|_| {}).unwrap();
        let (gone, _) = source.remove(7);
        let id = volume.find(&format!("\\{gone}")).unwrap().unwrap();
        volume.delete(id).unwrap();

        let (moving, data) = source.remove(4);
        let id = volume.find(&format!("\\{moving}")).unwrap().unwrap();
        let games = volume.find("\\Games").unwrap().unwrap();
        volume.rename(id, games, "moved.bin", false).unwrap();
        source.push(("Games\\moved.bin".to_string(), data));

        let fresh = ("Content\\fresh.bin".to_string(), random_bytes(50_000, 999));
        put_one(&mut volume, &fresh.0, &fresh.1);
        source.push(fresh);
        volume.close().unwrap();
    }

    let mut volume = FatxVolume::open(device.clone(), false).unwrap();
    let report = volume.check(false, |_| {}).unwrap();
    assert_eq!(report.errors(), 0, "{sector}-byte sectors");
    for (path, data) in &source {
        get_every_way(&mut volume, path, data);
    }
    (tree(&mut volume), strict.misaligned.load(Ordering::SeqCst))
}

#[test]
fn put_and_get_on_a_4096_drive_give_what_they_give_on_a_512_one() {
    let (on_plain, plain_misaligned) = put_and_get_on(512);
    let (on_four_k, four_k_misaligned) = put_and_get_on(4096);
    assert!(
        on_plain
            .iter()
            .any(|(path, size, _, _)| path.ends_with("fresh.bin") && *size == 50_000)
    );
    assert!(on_four_k == on_plain, "the drives don't hold the same things");
    assert_eq!(plain_misaligned, 0);
    assert_eq!(four_k_misaligned, 0);
}

/// A console drive formatted and filled, and the same bytes on another drive, as when the same
/// drive is shown through another adapter. Copies the parts that hold anything.
fn copy_what_is_there(from: &Device, to: &Device) {
    let scan = scanner::scan(from.as_ref()).unwrap();
    let mut windows = vec![(0u64, 4u64 << 20)];
    windows.extend(
        scan.partitions
            .iter()
            .map(|p| (p.offset(), (16u64 << 20).min(p.length()))),
    );
    for (offset, length) in windows {
        let mut bytes = vec![0u8; length as usize];
        from.read_at(offset, &mut bytes).unwrap();
        to.write_at(offset, &bytes).unwrap();
    }
}

fn content_of(device: &Device) -> scanner::DetectedPartition {
    let scan = scanner::scan(device.as_ref()).unwrap();
    scan.partitions.iter().find(|p| p.id() == "content").unwrap().clone()
}

#[test]
fn try_out_changes_made_through_one_adapter_apply_to_the_same_drive_through_the_other() {
    for (made_with, used_with) in [(512u32, 4096u32), (4096, 512)] {
        let (made, made_strict) = drive_with_sectors(6 * GIB, made_with);
        let (used, used_strict) = drive_with_sectors(6 * GIB, used_with);
        filled_drive(&made);
        copy_what_is_there(&made, &used);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("try.fxdiff");

        // changes made the way `put --diff` makes them: the drive is only read
        {
            let tried: Device = Arc::new(OverlayDevice::open_with_identity(made.clone(), &path, "console").unwrap());
            let mut volume = scanner::open_partition(&tried, &content_of(&tried), true).unwrap();
            let root = volume.root();
            let folder = volume.create_directory(root, "Try").unwrap();
            let new = volume.create_file(folder, "new.bin").unwrap();
            volume.write(new, 0, &random_bytes(77_777, 300)).unwrap();
            let odd = volume.find("\\odd.bin").unwrap().unwrap();
            volume.write(odd, 4090, b"across a sector").unwrap();
            let gone = volume.find("\\Games\\file0.bin").unwrap().unwrap();
            volume.delete(gone).unwrap();
            volume.close().unwrap();
            tried.flush().unwrap();
        }

        // what `ls --diff` shows, through the adapter they were made with
        let expected = {
            let tried: Device =
                Arc::new(OverlayDevice::open_read_only_with_identity(made.clone(), &path, "console").unwrap());
            let mut volume = scanner::open_partition(&tried, &content_of(&tried), false).unwrap();
            tree(&mut volume)
        };
        assert!(expected.iter().any(|(path, ..)| path == "\\Try\\new.bin"));
        assert!(!expected.iter().any(|(path, ..)| path == "\\Games\\file0.bin"));

        // `diff apply`, through the other
        let changes = OverlayDevice::open_read_only_with_identity(used.clone(), &path, "console").unwrap();
        assert!(changes.changed_count() > 0, "{made_with} then {used_with}");
        changes.apply_to(used.as_ref()).unwrap();

        let mut volume = scanner::open_partition(&used, &content_of(&used), false).unwrap();
        assert!(tree(&mut volume) == expected, "{made_with} then {used_with}");
        assert_eq!(volume.check(false, |_| {}).unwrap().errors(), 0);
        assert_eq!(used_strict.misaligned.load(Ordering::SeqCst), 0);

        // the drive the changes were kept for was never written to
        let mut original = scanner::open_partition(&made, &content_of(&made), false).unwrap();
        assert!(original.find("\\Games\\file0.bin").unwrap().is_some());
        assert!(original.find("\\Try").unwrap().is_none());
        assert_eq!(made_strict.misaligned.load(Ordering::SeqCst), 0);
    }
}
