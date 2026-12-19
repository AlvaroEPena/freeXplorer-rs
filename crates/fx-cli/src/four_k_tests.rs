//! The command line program on a drive that only does whole sectors of 4096 bytes, and on one
//! with 512, to see that what it does comes out the same. The drive is in memory and the program is
//! run as it is from a terminal, through `run`.

use std::fs;
use std::path::Path;
use std::sync::atomic::Ordering;

use crate::testing::{blank_drive, drive_with_volume, exec};

const LENGTH: u64 = 64 << 20;

fn bytes(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|n| {
            (n as u8)
                .wrapping_mul(31)
                .wrapping_add(seed)
                .wrapping_add((n >> 8) as u8)
        })
        .collect()
}

/// Folders and files on the PC with sizes on both sides of a sector, and what is in each.
fn host_tree(root: &Path) -> Vec<(String, Vec<u8>)> {
    let sizes = [
        0usize, 1, 511, 512, 513, 4095, 4096, 4097, 16_383, 16_384, 16_385, 100_000, 333_333,
    ];
    let folders = ["", "Games", "Games/Inner", "Content"];
    let mut files = Vec::new();
    for (n, size) in sizes.iter().enumerate() {
        let folder = folders[n % folders.len()];
        let relative = if folder.is_empty() {
            format!("f{n:02}.bin")
        } else {
            format!("{folder}/f{n:02}.bin")
        };
        let path = root.join(&relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let data = bytes(*size, n as u8);
        fs::write(&path, &data).unwrap();
        files.push((relative, data));
    }
    files
}

fn through_the_command_line(sector: u32) {
    let name = format!("test-device:sectors-{sector}");
    let drive = drive_with_volume(&name, LENGTH, sector);
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("tree");
    let files = host_tree(&source);
    let s = |path: &Path| path.to_str().unwrap().to_string();

    let put = exec(&["put", &name, &s(&source), "\\", "--verify"]);
    assert_eq!(put.code, 0, "{sector}: {}{}", put.out, put.err);

    let out = dir.path().join("out");
    let got = exec(&["get", &name, "\\tree", &s(&out)]);
    assert_eq!(got.code, 0, "{sector}: {}{}", got.out, got.err);
    for (relative, data) in &files {
        let copy = fs::read(out.join(relative)).unwrap_or_else(|e| panic!("{sector}: {relative}: {e}"));
        assert!(copy == *data, "{sector}: {relative} came back different");
    }

    // and the rest of what is done to a volume
    for args in [
        vec!["mkdir", &name, "\\New"],
        vec!["mv", &name, "\\tree\\Games", "\\New\\Games"],
        vec!["label", &name, "FOURK"],
    ] {
        let ran = exec(&args);
        assert_eq!(ran.code, 0, "{sector}: {args:?}: {}{}", ran.out, ran.err);
    }
    let listing = exec(&["ls", &name, "\\New\\Games\\Inner"]);
    assert!(listing.out.contains("f02.bin"), "{sector}: {}", listing.out);
    let removed = exec(&["rm", &name, "\\tree", "-r"]);
    assert_eq!(removed.code, 0, "{sector}: {}{}", removed.out, removed.err);
    let fsck = exec(&["fsck", &name]);
    assert_eq!(fsck.code, 0, "{sector}: {}{}", fsck.out, fsck.err);
    assert!(!fsck.out.contains("error"), "{sector}: {}", fsck.out);

    assert_eq!(
        drive.misaligned.load(Ordering::SeqCst),
        0,
        "{sector}: something reached the drive that wasn't whole sectors"
    );
}

#[test]
fn put_get_and_the_rest_work_on_a_drive_with_512_byte_sectors() {
    through_the_command_line(512);
}

#[test]
fn put_get_and_the_rest_work_on_a_drive_with_4096_byte_sectors() {
    through_the_command_line(4096);
}

/// A file put on a drive with this marker in it, and where the marker is on the drive.
fn put_with_marker(
    name: &str,
    drive: &crate::testing::Drive,
    dir: &Path,
) -> (std::path::PathBuf, Vec<u8>, usize, usize) {
    let source = dir.join("big.bin");
    let mut data = bytes(300_000, 3);
    let marker_at = 150_000;
    data[marker_at..marker_at + 16].copy_from_slice(b"FOURK-MARKER-001");
    fs::write(&source, &data).unwrap();
    let put = exec(&["put", name, source.to_str().unwrap(), "\\"]);
    assert_eq!(put.code, 0, "{}{}", put.out, put.err);
    let on_drive = drive
        .bytes()
        .windows(16)
        .position(|window| window == b"FOURK-MARKER-001")
        .expect("the file is on the drive");
    (source, data, marker_at, on_drive)
}

fn a_tolerant_get_zero_fills_the_bad_sector_and_asks_for_it_once(sector: u32) {
    let name = format!("test-device:tolerant-{sector}");
    let name = name.as_str();
    let drive = drive_with_volume(name, LENGTH, sector);
    let dir = tempfile::tempdir().unwrap();
    let (_, data, marker_at, on_drive) = put_with_marker(name, &drive, dir.path());
    // the file starts at a cluster, which is a whole number of sectors
    let file_start = on_drive - marker_at;
    let bad_from = on_drive / sector as usize * sector as usize;
    drive.unreadable(bad_from as u64, (bad_from + sector as usize) as u64);

    let out = dir.path().join("big.out");
    let got = exec(&[
        "get",
        name,
        "\\big.bin",
        out.to_str().unwrap(),
        "--tolerate-read-errors",
    ]);
    assert_eq!(got.code, 1, "{}{}", got.out, got.err);
    let mut expected = data.clone();
    expected[bad_from - file_start..(bad_from + sector as usize - file_start).min(data.len())].fill(0);
    assert!(
        fs::read(&out).unwrap() == expected,
        "what was copied isn't the file with that sector as zeros"
    );
    let report = fs::read_to_string(dir.path().join("big.out.bad-sectors.txt")).unwrap();
    // one range, as long as the sector and where the sector is in the file
    let line = format!("\\big.bin\t0x{:x}\t{sector}\t", bad_from - file_start);
    assert!(report.contains(&line), "{report}");
    assert_eq!(
        report.lines().filter(|line| line.starts_with("\\big.bin")).count(),
        1,
        "{report}"
    );

    // asked for as a sector, not as the eight pieces of 512 bytes it has, each of which would
    // be one more try at a drive that is failing
    let failed = drive.failed_reads.load(Ordering::SeqCst);
    assert!(failed <= 3, "{sector}: the bad sector was asked for {failed} times");
    assert_eq!(drive.misaligned.load(Ordering::SeqCst), 0);
}

#[test]
fn a_tolerant_get_on_a_4096_drive_asks_for_a_bad_sector_once() {
    a_tolerant_get_zero_fills_the_bad_sector_and_asks_for_it_once(4096);
}

#[test]
fn a_tolerant_get_on_a_512_drive_asks_for_a_bad_sector_once() {
    a_tolerant_get_zero_fills_the_bad_sector_and_asks_for_it_once(512);
}

#[test]
fn formatting_a_4096_drive_then_putting_and_getting_works() {
    let name = "test-device:format-4096";
    let drive = drive_with_volume(name, LENGTH, 4096);
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("tree");
    let files = host_tree(&source);
    let source = source.to_str().unwrap();
    assert_eq!(exec(&["put", name, source, "\\"]).code, 0);
    // everything on it is erased, and what is made again is as good as the first
    let formatted = exec(&["format", name, "--whole", "--label", "AGAIN", "--yes"]);
    assert_eq!(formatted.code, 0, "{}{}", formatted.out, formatted.err);
    assert!(exec(&["ls", name, "\\tree"]).code != 0, "the folder should be gone");
    let put = exec(&["put", name, source, "\\", "--verify"]);
    assert_eq!(put.code, 0, "{}{}", put.out, put.err);
    let out = dir.path().join("out");
    let got = exec(&["get", name, "\\tree", out.to_str().unwrap()]);
    assert_eq!(got.code, 0, "{}{}", got.out, got.err);
    for (relative, data) in &files {
        assert!(fs::read(out.join(relative)).unwrap() == *data, "{relative}");
    }
    let fsck = exec(&["fsck", name]);
    assert_eq!(fsck.code, 0, "{}{}", fsck.out, fsck.err);
    assert_eq!(drive.misaligned.load(Ordering::SeqCst), 0);
}

fn backup_and_restore_between(made_with: u32, restored_to: u32) {
    let from = format!("test-device:from-{made_with}");
    let to = format!("test-device:to-{restored_to}");
    let drive = drive_with_volume(&from, LENGTH, made_with);
    let (blank, _) = blank_drive(&to, LENGTH, restored_to);
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("tree");
    let files = host_tree(&source);
    assert_eq!(exec(&["put", &from, source.to_str().unwrap(), "\\"]).code, 0);

    let backup = dir.path().join("backup.img");
    let backed_up = exec(&["backup", &from, backup.to_str().unwrap()]);
    assert_eq!(backed_up.code, 0, "{made_with}: {}{}", backed_up.out, backed_up.err);
    let restored = exec(&["restore", backup.to_str().unwrap(), &to, "--yes"]);
    assert_eq!(
        restored.code, 0,
        "{made_with} to {restored_to}: {}{}",
        restored.out, restored.err
    );
    assert!(
        blank.bytes() == drive.bytes(),
        "{made_with} to {restored_to}: the drives differ"
    );

    // and what was put on is on the other one
    let out = dir.path().join("out");
    let got = exec(&["get", &to, "\\tree", out.to_str().unwrap()]);
    assert_eq!(got.code, 0, "{}{}", got.out, got.err);
    for (relative, data) in &files {
        assert!(fs::read(out.join(relative)).unwrap() == *data, "{relative}");
    }
    assert_eq!(drive.misaligned.load(Ordering::SeqCst), 0);
    assert_eq!(blank.misaligned.load(Ordering::SeqCst), 0);
}

#[test]
fn a_backup_made_on_a_4096_drive_restores_onto_a_512_one() {
    backup_and_restore_between(4096, 512);
}

#[test]
fn a_backup_made_on_a_512_drive_restores_onto_a_4096_one() {
    backup_and_restore_between(512, 4096);
}
