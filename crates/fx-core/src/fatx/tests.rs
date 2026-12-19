use std::sync::Arc;

use super::*;
use crate::device::{BlockDevice, Device, MemoryDevice, read_vec};
use crate::error::{Error, ErrorKind};
use crate::testing::*;

fn kind<T>(result: crate::Result<T>) -> ErrorKind {
    match result {
        Ok(_) => panic!("expected an error"),
        Err(err) => err.kind().expect("a file system error"),
    }
}

fn open(device: &Arc<MemoryDevice>) -> FatxVolume {
    let shared: Device = device.clone();
    FatxVolume::open(shared, true).unwrap()
}

// ---- formatting ----

#[test]
fn the_header_is_what_the_console_expects() {
    let device: Device = Arc::new(MemoryDevice::new(64 << 20));
    let options = FormatOptions {
        volume_id: Some(0x1122_3344),
        ..Default::default()
    };
    format(&device, 0, device.len(), &options, |_| {}).unwrap();

    let head = read_vec(device.as_ref(), 0, 16).unwrap();
    assert_eq!(&head[..4], b"XTAF");
    assert_eq!(head[4..8], [0x11, 0x22, 0x33, 0x44]);
    assert_eq!(head[8..12], [0, 0, 0, 0x20]); // sectors per cluster, big endian
    assert_eq!(head[12..16], [0, 0, 0, 1]); // root directory cluster

    // the rest of the page looks like a console-formatted drive: two zero bytes, then 0xFF
    let page = read_vec(device.as_ref(), 0, 0x1000).unwrap();
    assert_eq!(page[0x10..0x12], [0, 0]);
    assert!(page[0x12..].iter().all(|&b| b == 0xFF));
}

#[test]
fn a_32_bit_fat_starts_with_the_media_entry_and_a_closed_root() {
    let device: Device = Arc::new(MemoryDevice::new(2 << 30));
    format(&device, 0, device.len(), &FormatOptions::default(), |_| {}).unwrap();
    let fat = read_vec(device.as_ref(), 0x1000, 12).unwrap();
    assert_eq!(fat[0..4], [0xFF, 0xFF, 0xFF, 0xF8]);
    assert_eq!(fat[4..8], [0xFF, 0xFF, 0xFF, 0xFF]);
    assert_eq!(fat[8..12], [0, 0, 0, 0]);
}

#[test]
fn a_16_bit_fat_uses_16_bit_entries() {
    let device: Device = Arc::new(MemoryDevice::new(32 << 20));
    format(&device, 0, device.len(), &FormatOptions::default(), |_| {}).unwrap();
    assert_eq!(
        read_vec(device.as_ref(), 0x1000, 6).unwrap(),
        [0xFF, 0xF8, 0xFF, 0xFF, 0, 0]
    );
}

#[test]
fn the_root_directory_cluster_starts_empty() {
    let device: Device = Arc::new(MemoryDevice::new(64 << 20));
    let geometry = format(&device, 0, device.len(), &FormatOptions::default(), |_| {}).unwrap();
    let root = read_vec(
        device.as_ref(),
        geometry.cluster_offset(1),
        geometry.cluster_size as usize,
    )
    .unwrap();
    assert!(root.iter().all(|&b| b == 0xFF));
}

#[test]
fn formatting_stays_inside_the_requested_range() {
    let inner: Device = Arc::new(MemoryDevice::new(256 << 20));
    let recorder = Arc::new(RecordingDevice::new(inner));
    let device: Device = recorder.clone();
    format(&device, 64 << 20, 128 << 20, &FormatOptions::default(), |_| {}).unwrap();
    assert!(recorder.lowest_write() >= 64 << 20);
    assert!(recorder.highest_write_end() <= 192 << 20);
}

#[test]
fn a_volume_can_be_formatted_over_an_old_one() {
    let (device, mut volume) = create_default();
    let file = volume.create_file(volume.root(), "old.bin").unwrap();
    volume.write(file, 0, &random_bytes(100_000, 1)).unwrap();
    drop(volume);

    let shared: Device = device.clone();
    format(&shared, 0, shared.len(), &FormatOptions::default(), |_| {}).unwrap();
    let mut fresh = open(&device);
    assert!(fresh.children(fresh.root()).unwrap().is_empty());
}

#[test]
fn the_label_is_stored_in_name_txt() {
    let device = Arc::new(MemoryDevice::new(64 << 20));
    let shared: Device = device.clone();
    format(
        &shared,
        0,
        shared.len(),
        &FormatOptions {
            label: Some("My Drive".into()),
            ..Default::default()
        },
        |_| {},
    )
    .unwrap();
    let mut volume = open(&device);
    assert_eq!(volume.label().unwrap().as_deref(), Some("My Drive"));
    let node = volume.find("name.txt").unwrap().unwrap();
    assert_eq!(read_all(&mut volume, node)[..4], [0xFE, 0xFF, 0, b'M']);
}

#[test]
fn a_label_can_be_changed_and_removed() {
    let (_, mut volume) = create_default();
    assert_eq!(volume.label().unwrap(), None);
    volume.set_label("First").unwrap();
    volume.set_label("Second").unwrap();
    assert_eq!(volume.label().unwrap().as_deref(), Some("Second"));
    assert!(volume.set_label("this label is too long").is_err());
    volume.set_label("").unwrap();
    assert_eq!(volume.label().unwrap(), None);
    assert_clean(&mut volume);
}

#[test]
fn a_read_only_device_is_refused() {
    let memory = MemoryDevice::new(64 << 20);
    memory.set_writable(false);
    let device: Device = Arc::new(memory);
    assert_eq!(
        kind(format(&device, 0, device.len(), &FormatOptions::default(), |_| {})),
        ErrorKind::ReadOnly
    );
}

#[test]
fn the_little_endian_flavor_writes_fatx() {
    let device = Arc::new(MemoryDevice::new(64 << 20));
    let shared: Device = device.clone();
    let options = FormatOptions {
        flavor: Flavor::Xbox,
        volume_id: Some(0x0102_0304),
        ..Default::default()
    };
    format(&shared, 0, shared.len(), &options, |_| {}).unwrap();
    let head = read_vec(device.as_ref(), 0, 16).unwrap();
    assert_eq!(&head[..4], b"FATX");
    assert_eq!(head[4..8], [4, 3, 2, 1]);
    assert_eq!(open(&device).flavor(), Flavor::Xbox);
}

#[test]
fn something_that_isnt_fatx_is_refused() {
    let device: Device = Arc::new(MemoryDevice::new(64 << 20));
    assert_eq!(kind(FatxVolume::open(device, false)), ErrorKind::NotFatx);
}

// ---- reading and writing ----

#[test]
fn a_fresh_volume_is_empty_and_clean() {
    let (_, mut volume) = create_default();
    assert!(volume.children(volume.root()).unwrap().is_empty());
    assert_eq!(volume.free_bytes(), volume.total_bytes() - volume.cluster_size() as u64);
    assert_clean(&mut volume);
}

#[test]
fn new_files_have_no_attribute_bits_like_the_consoles_own() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    let file = volume.create_file(root, "plain.bin").unwrap();
    let dir = volume.create_directory(root, "folder").unwrap();
    assert_eq!(volume.info(file).attributes, Attributes::NONE);
    assert_eq!(volume.info(dir).attributes, Attributes::DIRECTORY);
}

#[test]
fn what_was_written_reads_back() {
    let (_, mut volume) = create_default();
    let dir = volume.create_directories("Content\\0000000000000000").unwrap();
    let file = volume.create_file(dir, "data.bin").unwrap();
    let data = random_bytes(100_000, 7);
    volume.write(file, 0, &data).unwrap();

    assert_eq!(volume.info(file).size, 100_000);
    assert_eq!(read_all(&mut volume, file), data);
    assert_clean(&mut volume);
}

#[test]
fn a_volume_survives_a_reopen() {
    let (device, mut volume) = create_default();
    let root = volume.root();
    let games = volume.create_directory(root, "Games").unwrap();
    let file = volume.create_file(games, "a.bin").unwrap();
    let data = random_bytes(333_333, 9);
    volume.write(file, 0, &data).unwrap();

    let mut volume = reopen(&device, volume);
    let again = volume.resolve("Games\\a.bin").unwrap();
    assert_eq!(read_all(&mut volume, again), data);
    assert_clean(&mut volume);
}

#[test]
fn partial_reads_at_odd_offsets() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    let file = volume.create_file(root, "x").unwrap();
    let data = random_bytes(70_000, 3);
    volume.write(file, 0, &data).unwrap();

    let mut buf = vec![0u8; 5000];
    assert_eq!(volume.read(file, 16_380, &mut buf).unwrap(), 5000);
    assert_eq!(buf, data[16_380..21_380]);
    assert_eq!(volume.read(file, 69_000, &mut buf).unwrap(), 1000);
    assert_eq!(volume.read(file, 70_000, &mut buf).unwrap(), 0);
    assert_eq!(volume.read(file, 99_999, &mut buf).unwrap(), 0);
}

#[test]
fn overwriting_in_the_middle_keeps_the_rest() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    let file = volume.create_file(root, "x").unwrap();
    let mut data = random_bytes(60_000, 4);
    volume.write(file, 0, &data).unwrap();

    let patch = random_bytes(9_000, 5);
    volume.write(file, 20_000, &patch).unwrap();
    data[20_000..29_000].copy_from_slice(&patch);

    assert_eq!(volume.info(file).size, 60_000);
    assert_eq!(read_all(&mut volume, file), data);
}

#[test]
fn appending_in_small_pieces() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    let file = volume.create_file(root, "log.txt").unwrap();
    let mut all = Vec::new();
    for i in 0..300u64 {
        let piece = random_bytes(1 + (i as usize * 7) % 900, i);
        let end = volume.info(file).size;
        volume.write(file, end, &piece).unwrap();
        all.extend_from_slice(&piece);
    }
    assert_eq!(read_all(&mut volume, file), all);
    assert_clean(&mut volume);
}

#[test]
fn writing_past_the_end_zero_fills_the_gap() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    let file = volume.create_file(root, "sparse").unwrap();
    volume.write(file, 50_000, &[1, 2, 3]).unwrap();

    let all = read_all(&mut volume, file);
    assert_eq!(all.len(), 50_003);
    assert!(all[..50_000].iter().all(|&b| b == 0));
    assert_eq!(all[50_000..], [1, 2, 3]);
}

#[test]
fn growing_a_file_never_exposes_old_data() {
    let (_, mut volume) = create(8 << 20, 0x20, Flavor::Xbox360);
    let root = volume.root();
    let junk = volume.create_file(root, "junk").unwrap();
    volume.write(junk, 0, &vec![0xAB; 1_000_000]).unwrap();
    volume.delete(junk).unwrap();

    let fresh = volume.create_file(root, "fresh").unwrap();
    volume.set_length(fresh, 600_000).unwrap();
    assert!(read_all(&mut volume, fresh).iter().all(|&b| b == 0));

    // and the same through a write that skips ahead
    let other = volume.create_file(root, "other").unwrap();
    volume.write(other, 300_000, &[9]).unwrap();
    assert!(read_all(&mut volume, other)[..300_000].iter().all(|&b| b == 0));
}

#[test]
fn truncating_down_frees_clusters_and_up_gives_zeros() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    let file = volume.create_file(root, "t").unwrap();
    volume.write(file, 0, &random_bytes(200_000, 1)).unwrap();
    let used_before = volume.total_bytes() - volume.free_bytes();

    volume.set_length(file, 20_000).unwrap();
    assert_eq!(volume.info(file).size, 20_000);
    assert!(volume.total_bytes() - volume.free_bytes() < used_before);
    assert_clean(&mut volume);

    volume.set_length(file, 40_000).unwrap();
    assert!(read_all(&mut volume, file)[20_000..].iter().all(|&b| b == 0));

    volume.set_length(file, 0).unwrap();
    assert_eq!(volume.info(file).first_cluster, 0);
    assert_eq!(volume.free_bytes(), volume.total_bytes() - volume.cluster_size() as u64);
    assert_clean(&mut volume);
}

#[test]
fn deleting_gives_the_space_back() {
    let (_, mut volume) = create_default();
    let free = volume.free_bytes();
    let root = volume.root();
    let file = volume.create_file(root, "big").unwrap();
    volume.write(file, 0, &vec![0u8; 3_000_000]).unwrap();
    assert!(volume.free_bytes() < free - 2_900_000);

    volume.delete(file).unwrap();
    assert_eq!(volume.free_bytes(), free);
    assert_eq!(volume.find("big").unwrap(), None);
    assert!(volume.info(file).is_deleted);
    assert_eq!(kind(volume.read(file, 0, &mut [0u8; 4])), ErrorKind::NotFound);
    assert_clean(&mut volume);
}

#[test]
fn a_directory_has_to_be_empty_to_be_deleted() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    let dir = volume.create_directory(root, "d").unwrap();
    let file = volume.create_file(dir, "f").unwrap();

    assert_eq!(kind(volume.delete(dir)), ErrorKind::DirectoryNotEmpty);
    volume.delete(file).unwrap();
    volume.delete(dir).unwrap();
    assert!(volume.children(root).unwrap().is_empty());
    assert_clean(&mut volume);
}

#[test]
fn names_ignore_case_but_keep_it() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    volume.create_file(root, "Hello.TXT").unwrap();
    assert!(volume.find("hello.txt").unwrap().is_some());
    let found = volume.find("HELLO.txt").unwrap().unwrap();
    assert_eq!(volume.info(found).name, "Hello.TXT");
    assert_eq!(kind(volume.create_file(root, "HELLO.TXT")), ErrorKind::AlreadyExists);
}

#[test]
fn bad_names_are_rejected() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    for bad in ["a?b", "", "tab\there", "\u{fc}"] {
        assert_eq!(kind(volume.create_file(root, bad)), ErrorKind::InvalidName, "{bad:?}");
    }
    // too long is its own error, ENAMETOOLONG rather than EINVAL once it reaches a mount
    assert_eq!(kind(volume.create_file(root, &"x".repeat(43))), ErrorKind::PathTooLong);
}

#[test]
fn long_names_are_refused_unless_cutting_is_on() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    let long = format!("{} (USA) (En,Fr,De)", "Some Very Long Game Title".repeat(2));
    assert!(!volume.shortens_names());
    assert_eq!(kind(volume.create_directory(root, &long)), ErrorKind::PathTooLong);
}

#[test]
fn with_cutting_on_a_long_name_works_everywhere_and_stays_the_same_node() {
    let (_, mut volume) = create_default();
    volume.set_shorten_names(true);
    let root = volume.root();
    let long = "A Very Long Game Title That Goes On And On Forever".to_string();
    let other = "A Very Long Game Title That Goes On And On Forever Too".to_string();

    let dir = volume.create_directory(root, &long).unwrap();
    let stored = volume.info(dir).name;
    assert!(stored.chars().count() <= 42 && stored.contains('~'), "{stored}");

    // found again by the long name, by the stored one, and through a path
    assert_eq!(volume.find_child(root, &long).unwrap(), Some(dir));
    assert_eq!(volume.find_child(root, &stored).unwrap(), Some(dir));
    assert_eq!(volume.find(&format!("\\{long}")).unwrap(), Some(dir));
    // a second long name with the same start is a different folder, not the first one again
    assert_eq!(volume.find_child(root, &other).unwrap(), None);
    let second = volume.create_directory(root, &other).unwrap();
    assert_ne!(second, dir);

    // files inside, made through a path
    let inner = volume
        .create_directories(&format!("{long}\\{}", "z".repeat(60)))
        .unwrap();
    assert_eq!(volume.parent_of(inner), Some(dir));

    // renaming to a long name
    let file = volume.create_file(root, "plain.bin").unwrap();
    volume
        .rename(file, root, &format!("{}.bin", "r".repeat(70)), false)
        .unwrap();
    assert!(volume.info(file).name.ends_with(".bin") && volume.info(file).name.chars().count() == 42);

    // short names behave exactly as before
    assert_eq!(kind(volume.create_file(root, "bad?name")), ErrorKind::InvalidName);
    volume.flush().unwrap();
}

#[test]
fn long_paths_are_refused() {
    let (_, mut volume) = create_default();
    let mut dir = volume.root();
    let mut failure = None;
    for _ in 0..20 {
        match volume.create_directory(dir, &"d".repeat(30)) {
            Ok(next) => dir = next,
            Err(err) => {
                failure = Some(err);
                break;
            }
        }
    }
    assert_eq!(failure.unwrap().kind(), Some(ErrorKind::PathTooLong));
}

#[test]
fn directories_grow_past_one_cluster() {
    let (device, mut volume) = create_default();
    let root = volume.root();
    let dir = volume.create_directory(root, "many").unwrap();
    for i in 0..700 {
        volume.create_file(dir, &format!("file{i:04}.dat")).unwrap();
    }
    assert_eq!(volume.children(dir).unwrap().len(), 700);
    assert_clean(&mut volume);

    let mut volume = reopen(&device, volume);
    let dir = volume.resolve("many").unwrap();
    assert_eq!(volume.children(dir).unwrap().len(), 700);
    assert!(volume.find("many\\file0699.dat").unwrap().is_some());
    assert_clean(&mut volume);
}

#[test]
fn deleted_slots_get_reused() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    let dir = volume.create_directory(root, "d").unwrap();
    let nodes: Vec<NodeId> = (0..50)
        .map(|i| volume.create_file(dir, &format!("f{i}")).unwrap())
        .collect();
    let clusters = volume.nodes[dir.0].map.as_ref().unwrap().count();

    for node in nodes.iter().step_by(2) {
        volume.delete(*node).unwrap();
    }
    for i in 0..25 {
        volume.create_file(dir, &format!("new{i}")).unwrap();
    }

    assert_eq!(volume.children(dir).unwrap().len(), 50);
    assert_eq!(volume.nodes[dir.0].map.as_ref().unwrap().count(), clusters);
    assert_clean(&mut volume);
}

#[test]
fn a_directory_stops_at_4096_entries() {
    let (_, mut volume) = create(64 << 20, 8, Flavor::Xbox360);
    let root = volume.root();
    let dir = volume.create_directory(root, "full").unwrap();
    for i in 0..4096 {
        volume.create_file(dir, &i.to_string()).unwrap();
    }
    assert_eq!(kind(volume.create_file(dir, "one-too-many")), ErrorKind::DirectoryFull);

    let gone = volume.find("full\\17").unwrap().unwrap();
    volume.delete(gone).unwrap();
    volume.create_file(dir, "fits-now").unwrap();
    assert_clean(&mut volume);
}

// ---- renaming ----

#[test]
fn renaming_in_place() {
    let (device, mut volume) = create_default();
    let root = volume.root();
    let file = volume.create_file(root, "before.bin").unwrap();
    volume.write(file, 0, &random_bytes(5000, 1)).unwrap();

    volume.rename(file, root, "after.bin", false).unwrap();
    assert_eq!(volume.find("before.bin").unwrap(), None);
    assert_eq!(volume.find("after.bin").unwrap(), Some(file));

    let mut volume = reopen(&device, volume);
    let again = volume.resolve("after.bin").unwrap();
    assert_eq!(volume.info(again).size, 5000);
    assert_clean(&mut volume);
}

#[test]
fn a_rename_can_change_only_the_case() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    let file = volume.create_file(root, "readme.txt").unwrap();
    volume.rename(file, root, "README.TXT", false).unwrap();
    let found = volume.find("readme.txt").unwrap().unwrap();
    assert_eq!(volume.info(found).name, "README.TXT");
}

#[test]
fn moving_a_directory_takes_its_children_along() {
    let (device, mut volume) = create_default();
    let root = volume.root();
    let a = volume.create_directory(root, "a").unwrap();
    let b = volume.create_directory(root, "b").unwrap();
    let inner = volume.create_directory(a, "inner").unwrap();
    let file = volume.create_file(inner, "deep.bin").unwrap();
    let data = random_bytes(40_000, 11);
    volume.write(file, 0, &data).unwrap();

    volume.rename(a, b, "moved", false).unwrap();
    assert_eq!(volume.find("a").unwrap(), None);
    assert_eq!(volume.info(file).path, "\\b\\moved\\inner\\deep.bin");

    let mut volume = reopen(&device, volume);
    let moved = volume.resolve("b\\moved\\inner\\deep.bin").unwrap();
    assert_eq!(read_all(&mut volume, moved), data);
    assert_clean(&mut volume);
}

#[test]
fn a_directory_cant_move_into_itself() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    let a = volume.create_directory(root, "a").unwrap();
    let b = volume.create_directory(a, "b").unwrap();
    assert!(volume.rename(a, b, "a", false).is_err());
    assert!(volume.rename(a, a, "a2", false).is_err());
}

#[test]
fn renaming_over_an_existing_file_only_when_asked() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    let one = volume.create_file(root, "one").unwrap();
    let two = volume.create_file(root, "two").unwrap();
    volume.write(one, 0, &[1]).unwrap();
    volume.write(two, 0, &[2]).unwrap();

    assert_eq!(kind(volume.rename(one, root, "two", false)), ErrorKind::AlreadyExists);
    volume.rename(one, root, "two", true).unwrap();
    let now = volume.find("two").unwrap().unwrap();
    assert_eq!(read_all(&mut volume, now), [1]);
    assert!(volume.info(two).is_deleted);
    assert_clean(&mut volume);
}

// ---- trouble ----

#[test]
fn a_full_disk_leaves_everything_consistent() {
    let (_, mut volume) = create(6 << 20, 0x20, Flavor::Xbox360);
    let root = volume.root();
    let mut kept = Vec::new();
    let mut full = None;
    for i in 0..100u64 {
        let file = volume.create_file(root, &format!("f{i}")).unwrap();
        let data = random_bytes(500_000 + i as usize, i);
        match volume.write(file, 0, &data) {
            Ok(()) => kept.push((file, data)),
            Err(err) => {
                full = Some(err);
                break;
            }
        }
    }
    assert_eq!(full.unwrap().kind(), Some(ErrorKind::DiskFull));
    for (file, data) in &kept {
        assert_eq!(&read_all(&mut volume, *file), data);
    }
    assert_clean(&mut volume);

    // and space freed up is usable again
    volume.delete(kept[0].0).unwrap();
    let again = volume.create_file(root, "again").unwrap();
    volume.write(again, 0, &random_bytes(400_000, 1)).unwrap();
    assert_clean(&mut volume);
}

#[test]
fn a_failed_extend_changes_nothing() {
    let (_, mut volume) = create(4 << 20, 0x20, Flavor::Xbox360);
    let root = volume.root();
    let file = volume.create_file(root, "f").unwrap();
    volume.write(file, 0, &[0u8; 1000]).unwrap();
    let free = volume.free_bytes();

    assert!(volume.set_length(file, 3_900_000_000).is_err());
    assert!(volume.write(file, 0, &vec![0u8; 8_000_000]).is_err());
    assert_eq!(volume.info(file).size, 1000);
    assert_eq!(volume.free_bytes(), free);
    assert_clean(&mut volume);
}

#[test]
fn four_gigabytes_is_the_ceiling() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    let file = volume.create_file(root, "huge").unwrap();
    assert_eq!(kind(volume.set_length(file, 0x1_0000_0000)), ErrorKind::FileTooLarge);
    assert_eq!(kind(volume.write(file, 0xFFFF_FFFF, &[0, 0])), ErrorKind::FileTooLarge);
}

#[test]
fn overflowing_write_offsets_are_rejected() {
    let (_, mut volume) = create_default();
    let file = volume.create_file(volume.root(), "overflow.bin").unwrap();
    assert_eq!(kind(volume.write(file, u64::MAX, &[0xA5])), ErrorKind::FileTooLarge);
    assert_eq!(volume.info(file).size, 0);
}

#[test]
fn read_only_file_attributes_block_content_changes_but_can_be_cleared() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    let file = volume.create_file(root, "protected.bin").unwrap();
    volume.write(file, 0, b"keep me").unwrap();
    volume.set_attributes(file, Attributes::READ_ONLY).unwrap();

    assert_eq!(kind(volume.write(file, 0, b"overwrite")), ErrorKind::ReadOnly);
    assert_eq!(kind(volume.set_length(file, 0)), ErrorKind::ReadOnly);
    assert_eq!(kind(volume.delete(file)), ErrorKind::ReadOnly);
    assert_eq!(
        kind(volume.rename(file, root, "renamed.bin", false)),
        ErrorKind::ReadOnly
    );

    volume.set_attributes(file, Attributes::NONE).unwrap();
    volume.write(file, 0, b"changed").unwrap();
    assert_eq!(read_all(&mut volume, file), b"changed");
}

#[test]
fn a_fragmented_file_reads_back_right() {
    let (device, mut volume) = create(32 << 20, 8, Flavor::Xbox360);
    let root = volume.root();
    let fillers: Vec<NodeId> = (0..200)
        .map(|i| {
            let f = volume.create_file(root, &format!("filler{i}")).unwrap();
            volume.write(f, 0, &[0u8; 4096]).unwrap();
            f
        })
        .collect();
    for f in fillers.iter().step_by(2) {
        volume.delete(*f).unwrap();
    }

    let big = volume.create_file(root, "big").unwrap();
    let data = random_bytes(600_000, 21);
    volume.write(big, 0, &data).unwrap();
    assert!(
        volume.nodes[big.0].map.as_ref().unwrap().extents().len() > 20,
        "the file needs to be spread out"
    );

    let mut volume = reopen(&device, volume);
    let big = volume.resolve("big").unwrap();
    assert_eq!(read_all(&mut volume, big), data);
    assert_clean(&mut volume);
}

#[test]
fn a_fresh_file_is_one_contiguous_run() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    let file = volume.create_file(root, "seq").unwrap();
    for _ in 0..40 {
        let end = volume.info(file).size;
        volume.write(file, end, &[0u8; 50_000]).unwrap();
    }
    assert_eq!(volume.nodes[file.0].map.as_ref().unwrap().extents().len(), 1);
}

#[test]
fn fsck_does_not_release_orphans_when_ownership_is_uncertain() {
    let (device, mut volume) = create_default();
    let root = volume.root();
    let one = volume.create_file(root, "one.bin").unwrap();
    let two = volume.create_file(root, "two.bin").unwrap();
    volume.write(one, 0, &[0x11; 1024]).unwrap();
    volume.write(two, 0, &[0x22; 1024]).unwrap();

    let shared_cluster = volume.info(one).first_cluster;
    let now_orphaned_cluster = volume.info(two).first_cluster;
    let two_slot = volume.nodes[two.0].slot;
    let two_entry = volume.slot_offset(root, two_slot);
    // XTAF stores the cluster number in big-endian order. Point two.bin at one.bin's
    // cluster, leaving its former cluster allocated but without an owner.
    device
        .write_at(two_entry + 0x2C, &shared_cluster.to_be_bytes())
        .unwrap();
    volume.fat.flush().unwrap();

    let report = volume.check(true, |_| {}).unwrap();
    assert!(report.errors() > 0, "the cross-linked chain must be reported");
    assert!(report.orphan_clusters > 0, "the former chain should be orphaned");
    assert_eq!(
        report.fixed_clusters, 0,
        "repair must be refused after structural errors"
    );
    assert_ne!(
        volume.fat.get(now_orphaned_cluster).unwrap(),
        0,
        "the orphan's FAT entry must remain allocated"
    );
}

#[test]
fn fsck_does_not_free_clusters_hidden_by_an_invalid_directory_entry() {
    let (device, mut volume) = create_default();
    let root = volume.root();
    let file = volume.create_file(root, "hidden.bin").unwrap();
    volume.write(file, 0, &[0x5A; 1024]).unwrap();
    let first_cluster = volume.info(file).first_cluster;
    let slot = volume.nodes[file.0].slot;
    let entry = volume.slot_offset(root, slot);
    // A non-deleted entry with an impossible name length must make the directory unreadable,
    // not disappear from fsck's ownership walk as if it were a deleted slot.
    device.write_at(entry, &[0xFE]).unwrap();

    let report = volume.check(true, |_| {}).unwrap();
    assert!(report.errors() > 0);
    assert!(report.orphan_clusters > 0);
    assert_eq!(report.fixed_clusters, 0);
    assert_ne!(volume.fat.get(first_cluster).unwrap(), 0);
}

#[test]
fn directories_beyond_the_console_entry_limit_are_rejected_while_loading() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    let dir = volume.create_directory(root, "oversized").unwrap();
    volume.ensure_map(dir).unwrap();
    // A 16 KiB cluster contains 256 64-byte FATX entries. Seventeen clusters
    // exceed the supported 4096-entry limit.
    volume.extend(dir, 16).unwrap();
    let clusters: Vec<u32> = volume.nodes[dir.0]
        .map
        .as_ref()
        .unwrap()
        .extents()
        .iter()
        .flat_map(|extent| (0..extent.length).map(move |i| extent.disk + i as u32))
        .collect();
    let deleted_slots = vec![0xE5; volume.geometry.cluster_size as usize];
    for cluster in clusters {
        volume
            .device
            .write_at(volume.geometry.cluster_offset(cluster), &deleted_slots)
            .unwrap();
    }
    volume.nodes[dir.0].children = None;
    assert!(
        volume.children(dir).is_err(),
        "loading must stop at the maximum entry count"
    );
}

#[test]
fn read_only_volumes_refuse_changes() {
    let (device, mut volume) = create_default();
    let root = volume.root();
    volume.create_file(root, "a").unwrap();
    drop(volume);

    let shared: Device = device.clone();
    let mut ro = FatxVolume::open(shared, false).unwrap();
    assert!(ro.is_read_only());
    let a = ro.resolve("a").unwrap();
    let root = ro.root();
    assert_eq!(kind(ro.create_file(root, "b")), ErrorKind::ReadOnly);
    assert_eq!(kind(ro.write(a, 0, &[1])), ErrorKind::ReadOnly);
    assert_eq!(kind(ro.delete(a)), ErrorKind::ReadOnly);
    assert_eq!(kind(ro.rename(a, root, "c", false)), ErrorKind::ReadOnly);
}

#[test]
fn timestamps_are_set_and_kept() {
    use chrono::{Duration, Local, NaiveDate};

    let (device, mut volume) = create_default();
    let root = volume.root();
    let file = volume.create_file(root, "t").unwrap();
    let age = Local::now().naive_local() - volume.info(file).created;
    assert!(age < Duration::minutes(2) && age > Duration::minutes(-2), "{age}");

    let stamp = NaiveDate::from_ymd_opt(2012, 3, 4)
        .unwrap()
        .and_hms_opt(5, 6, 8)
        .unwrap();
    volume
        .set_times(
            file,
            Some(stamp),
            Some(stamp + Duration::hours(1)),
            Some(stamp + Duration::hours(2)),
        )
        .unwrap();

    let mut volume = reopen(&device, volume);
    let back = volume.resolve("t").unwrap();
    let info = volume.info(back);
    assert_eq!(info.created, stamp);
    assert_eq!(info.modified, stamp + Duration::hours(1));
    assert_eq!(info.accessed, stamp + Duration::hours(2));
}

#[test]
fn attributes_keep_the_directory_bit() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    let dir = volume.create_directory(root, "d").unwrap();
    volume.set_attributes(dir, Attributes::HIDDEN).unwrap();
    let info = volume.info(dir);
    assert!(info.is_directory);
    assert!(info.attributes.contains(Attributes::HIDDEN));
}

#[test]
fn a_32_bit_fat_with_small_clusters_works() {
    let (device, mut volume) = create(2 << 30, 8, Flavor::Xbox360);
    assert_eq!(volume.geometry().fat_entry_size, 4);
    let root = volume.root();
    let x = volume.create_directory(root, "x").unwrap();
    let file = volume.create_file(x, "y").unwrap();
    let data = random_bytes(2_500_000, 5);
    volume.write(file, 0, &data).unwrap();

    let mut volume = reopen(&device, volume);
    let file = volume.resolve("x\\y").unwrap();
    assert_eq!(read_all(&mut volume, file), data);
    assert_clean(&mut volume);
}

#[test]
fn a_16_bit_fat_works() {
    let (device, mut volume) = create(40 << 20, 0x20, Flavor::Xbox360);
    assert_eq!(volume.geometry().fat_entry_size, 2);
    let root = volume.root();
    let file = volume.create_file(root, "y").unwrap();
    let data = random_bytes(900_000, 6);
    volume.write(file, 0, &data).unwrap();

    let mut volume = reopen(&device, volume);
    let file = volume.resolve("y").unwrap();
    assert_eq!(read_all(&mut volume, file), data);
    assert_clean(&mut volume);
}

#[test]
fn little_endian_volumes_work_too() {
    use chrono::NaiveDate;

    let (device, mut volume) = create(64 << 20, 0x20, Flavor::Xbox);
    let root = volume.root();
    let dir = volume.create_directory(root, "Dir").unwrap();
    let file = volume.create_file(dir, "file.bin").unwrap();
    let data = random_bytes(123_456, 2);
    volume.write(file, 0, &data).unwrap();
    let when = NaiveDate::from_ymd_opt(2004, 7, 8)
        .unwrap()
        .and_hms_opt(9, 10, 12)
        .unwrap();
    volume.set_times(file, Some(when), Some(when), Some(when)).unwrap();

    let mut volume = reopen(&device, volume);
    let back = volume.resolve("Dir\\file.bin").unwrap();
    assert_eq!(volume.flavor(), Flavor::Xbox);
    assert_eq!(read_all(&mut volume, back), data);
    assert_eq!(volume.info(back).modified, when);
    assert_clean(&mut volume);
}

#[test]
fn entries_not_flushed_yet_are_written_by_flush() {
    let (device, mut volume) = create_default();
    let root = volume.root();
    let file = volume.create_file(root, "f").unwrap();
    volume.write(file, 0, &[0u8; 100]).unwrap();
    volume.write(file, 10, &[0u8; 5]).unwrap(); // overwrite only, so the entry stays dirty
    let modified = volume.info(file).modified;
    volume.flush().unwrap();

    let shared: Device = device.clone();
    let mut other = FatxVolume::open(shared, false).unwrap();
    let again = other.resolve("f").unwrap();
    assert_eq!(other.info(again).modified, modified);
}

#[test]
fn reading_a_directory_as_a_file_or_the_other_way_round_is_refused() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    let dir = volume.create_directory(root, "d").unwrap();
    let file = volume.create_file(root, "f").unwrap();
    assert_eq!(kind(volume.read(dir, 0, &mut [0u8; 4])), ErrorKind::IsADirectory);
    assert_eq!(kind(volume.children(file)), ErrorKind::NotADirectory);
    assert_eq!(kind(volume.create_file(file, "x")), ErrorKind::NotADirectory);
}

#[test]
fn a_cut_down_cache_changes_nothing_but_speed() {
    let (device, mut volume) = create(64 << 20, 8, Flavor::Xbox360);
    volume.fat = crate::fatx::fat::FatTable::with_cache(device.clone(), &volume.geometry.clone(), true, 4);
    let root = volume.root();
    let file = volume.create_file(root, "f").unwrap();
    let data = random_bytes(3_000_000, 3);
    volume.write(file, 0, &data).unwrap();
    assert_eq!(read_all(&mut volume, file), data);
    assert_clean(&mut volume);
}

// ---- the check ----

#[test]
fn a_leaked_cluster_is_found_and_released() {
    let (device, mut volume) = create_default();
    let root = volume.root();
    let file = volume.create_file(root, "f").unwrap();
    volume.write(file, 0, &[1u8; 100]).unwrap();
    volume.flush().unwrap();

    // mark a cluster used without any file owning it
    volume.set_fat(100, volume.geometry.end_of_chain()).unwrap();
    volume.flush().unwrap();

    let mut volume = reopen(&device, volume);
    let report = volume.check(false, |_| {}).unwrap();
    assert_eq!(report.orphan_clusters, 1);
    assert_eq!(report.errors(), 0);
    assert!(report.warnings() > 0);

    let fixed = volume.check(true, |_| {}).unwrap();
    assert_eq!(fixed.fixed_clusters, 1);
    assert_clean(&mut volume);
}

#[test]
fn a_cut_chain_is_an_error() {
    let (device, mut volume) = create(8 << 20, 8, Flavor::Xbox360);
    let root = volume.root();
    let file = volume.create_file(root, "f").unwrap();
    volume.write(file, 0, &random_bytes(100_000, 1)).unwrap();
    volume.flush().unwrap();

    // free the second cluster of the file
    let second = volume.nodes[file.0].map.as_ref().unwrap().cluster_at(1).unwrap();
    volume.set_fat(second, 0).unwrap();
    volume.flush().unwrap();

    let mut volume = reopen(&device, volume);
    let report = volume.check(false, |_| {}).unwrap();
    assert!(report.errors() > 0);
    assert!(report.issues.iter().any(|i| i.message.contains("\\f")));
}

#[test]
fn files_sharing_a_cluster_are_an_error() {
    let (device, mut volume) = create(8 << 20, 8, Flavor::Xbox360);
    let root = volume.root();
    let a = volume.create_file(root, "a").unwrap();
    let b = volume.create_file(root, "b").unwrap();
    volume.write(a, 0, &[1u8; 100]).unwrap();
    volume.write(b, 0, &[2u8; 100]).unwrap();
    let shared = volume.nodes[a.0].first_cluster;
    volume.nodes[b.0].first_cluster = shared;
    volume.write_entry(b).unwrap();
    volume.flush().unwrap();

    let mut volume = reopen(&device, volume);
    let report = volume.check(false, |_| {}).unwrap();
    assert!(
        report.issues.iter().any(|i| i.message.contains("already used")),
        "{:?}",
        report.issues
    );
}

#[test]
fn the_report_counts_what_is_there() {
    let (_, mut volume) = create_default();
    let root = volume.root();
    let dir = volume.create_directory(root, "d").unwrap();
    for i in 0..3 {
        let f = volume.create_file(dir, &format!("f{i}")).unwrap();
        volume.write(f, 0, &vec![0u8; 20_000]).unwrap();
    }
    let report = volume.check(false, |_| {}).unwrap();
    assert_eq!((report.directories, report.files, report.file_bytes), (2, 3, 60_000));
    assert!(report.is_clean());
}

// ---- random operations against a plain model, and power cuts ----

mod model {
    use std::collections::{HashMap, HashSet};

    use super::*;

    pub struct Model {
        pub files: HashMap<String, Vec<u8>>,
        pub dirs: HashSet<String>,
    }

    impl Model {
        pub fn new() -> Model {
            Model {
                files: HashMap::new(),
                dirs: HashSet::from([String::new()]),
            }
        }
    }

    const NAMES: [&str; 12] = [
        "a",
        "b",
        "c",
        "Content",
        "save.dat",
        "Game 1",
        "x.bin",
        "y.bin",
        "0000000000000000",
        "Headers",
        "TITLE",
        "t",
    ];

    fn join(dir: &str, name: &str) -> String {
        if dir.is_empty() {
            name.to_string()
        } else {
            format!("{dir}\\{name}")
        }
    }

    fn parent_of(path: &str) -> String {
        path.rfind('\\').map_or(String::new(), |i| path[..i].to_string())
    }

    fn name_of(path: &str) -> String {
        path.rfind('\\').map_or(path.to_string(), |i| path[i + 1..].to_string())
    }

    fn content(rng: &mut Rng, max: usize) -> Vec<u8> {
        let length = match rng.below(100) {
            0..40 => rng.below(1000),
            40..80 => rng.below(65_000),
            80..95 => rng.below(300_000),
            _ => rng.below(1_500_000),
        }
        .min(max);
        let mut data = vec![0u8; length];
        rng.fill(&mut data);
        data
    }

    /// Does one random thing to the volume and the model. Running out of space or path
    /// length is allowed, and the volume then has to be exactly as it was.
    pub fn step(vol: &mut FatxVolume, m: &mut Model, rng: &mut Rng, allow_moves: bool, max_size: usize) {
        match apply(vol, m, rng, allow_moves, max_size) {
            Ok(()) => {}
            Err(Error::Fatx {
                kind: ErrorKind::DiskFull | ErrorKind::PathTooLong,
                ..
            }) => {}
            Err(other) => panic!("unexpected: {other}"),
        }
    }

    fn apply(
        vol: &mut FatxVolume,
        m: &mut Model,
        rng: &mut Rng,
        allow_moves: bool,
        max_size: usize,
    ) -> crate::Result<()> {
        let roll = rng.below(100);
        let mut dirs: Vec<String> = m.dirs.iter().cloned().collect();
        dirs.sort();
        let mut files: Vec<String> = m.files.keys().cloned().collect();
        files.sort();

        if roll < 22 {
            let dir = dirs[rng.below(dirs.len())].clone();
            let path = join(&dir, NAMES[rng.below(NAMES.len())]);
            if m.files.contains_key(&path) || m.dirs.contains(&path) {
                return Ok(());
            }
            let parent = vol.resolve(&dir)?;
            let node = vol.create_file(parent, &name_of(&path))?;
            m.files.insert(path.clone(), Vec::new());
            let data = content(rng, max_size);
            vol.write(node, 0, &data)?;
            m.files.insert(path, data);
        } else if roll < 36 && !files.is_empty() {
            let path = files[rng.below(files.len())].clone();
            let add = content(rng, max_size.min(100_000));
            let node = vol.resolve(&path)?;
            let end = vol.info(node).size;
            vol.write(node, end, &add)?;
            m.files.get_mut(&path).unwrap().extend_from_slice(&add);
        } else if roll < 48 && !files.is_empty() {
            let path = files[rng.below(files.len())].clone();
            let old = m.files[&path].clone();
            let offset = rng.below(old.len() + 5000);
            let patch = content(rng, max_size.min(30_000));
            if patch.is_empty() {
                return Ok(());
            }
            let node = vol.resolve(&path)?;
            vol.write(node, offset as u64, &patch)?;
            let mut next = vec![0u8; old.len().max(offset + patch.len())];
            next[..old.len()].copy_from_slice(&old);
            next[offset..offset + patch.len()].copy_from_slice(&patch);
            m.files.insert(path, next);
        } else if roll < 58 && !files.is_empty() {
            let path = files[rng.below(files.len())].clone();
            let old = m.files[&path].clone();
            let length = rng.below(old.len() + 20_000);
            let node = vol.resolve(&path)?;
            vol.set_length(node, length as u64)?;
            let mut next = vec![0u8; length];
            let keep = old.len().min(length);
            next[..keep].copy_from_slice(&old[..keep]);
            m.files.insert(path, next);
        } else if roll < 70 && !files.is_empty() {
            let path = files[rng.below(files.len())].clone();
            let node = vol.resolve(&path)?;
            vol.delete(node)?;
            m.files.remove(&path);
        } else if roll < 77 {
            let dir = dirs[rng.below(dirs.len())].clone();
            let path = join(&dir, NAMES[rng.below(NAMES.len())]);
            if m.files.contains_key(&path) || m.dirs.contains(&path) {
                return Ok(());
            }
            let parent = vol.resolve(&dir)?;
            vol.create_directory(parent, &name_of(&path))?;
            m.dirs.insert(path);
        } else if roll < 82 && dirs.len() > 1 {
            let path = dirs[rng.range(1, dirs.len())].clone();
            let empty = !m
                .files
                .keys()
                .chain(m.dirs.iter())
                .any(|p| *p != path && parent_of(p) == path);
            let node = vol.resolve(&path)?;
            if !empty {
                assert!(vol.delete(node).is_err(), "a directory with things in it was deleted");
                return Ok(());
            }
            vol.delete(node)?;
            m.dirs.remove(&path);
        } else if roll < 93 && !files.is_empty() {
            let from = files[rng.below(files.len())].clone();
            let to_dir = if allow_moves {
                dirs[rng.below(dirs.len())].clone()
            } else {
                parent_of(&from)
            };
            let to = join(&to_dir, NAMES[rng.below(NAMES.len())]);
            if m.dirs.contains(&to) {
                return Ok(());
            }
            let exists = m.files.contains_key(&to) && to != from;
            let replace = rng.below(2) == 0;
            let node = vol.resolve(&from)?;
            let target = vol.resolve(&to_dir)?;
            if exists && !replace {
                assert!(vol.rename(node, target, &name_of(&to), false).is_err());
                return Ok(());
            }
            vol.rename(node, target, &name_of(&to), replace)?;
            let data = m.files.remove(&from).unwrap();
            m.files.remove(&to);
            m.files.insert(to, data);
        } else if dirs.len() > 1 {
            let from = dirs[rng.range(1, dirs.len())].clone();
            let to_dir = if allow_moves {
                dirs[rng.below(dirs.len())].clone()
            } else {
                parent_of(&from)
            };
            let to = join(&to_dir, NAMES[rng.below(NAMES.len())]);
            let into_self = to_dir == from || to_dir.starts_with(&format!("{from}\\"));
            if m.files.contains_key(&to) || m.dirs.contains(&to) || into_self {
                if into_self && !m.files.contains_key(&to) && !m.dirs.contains(&to) {
                    let node = vol.resolve(&from)?;
                    let target = vol.resolve(&to_dir)?;
                    assert!(vol.rename(node, target, &name_of(&to), false).is_err());
                }
                return Ok(());
            }
            let node = vol.resolve(&from)?;
            let target = vol.resolve(&to_dir)?;
            vol.rename(node, target, &name_of(&to), false)?;

            let prefix = format!("{from}\\");
            let moved: Vec<String> = m.files.keys().filter(|p| p.starts_with(&prefix)).cloned().collect();
            for path in moved {
                let data = m.files.remove(&path).unwrap();
                m.files.insert(format!("{to}{}", &path[from.len()..]), data);
            }
            let moved: Vec<String> = m
                .dirs
                .iter()
                .filter(|p| **p == from || p.starts_with(&prefix))
                .cloned()
                .collect();
            for path in moved {
                m.dirs.remove(&path);
                m.dirs.insert(format!("{to}{}", &path[from.len()..]));
            }
        }
        Ok(())
    }

    /// The volume and the model have to say the same thing.
    pub fn compare(vol: &mut FatxVolume, m: &Model, wher: &str) {
        let mut seen_files = HashSet::new();
        let mut seen_dirs = HashSet::from([String::new()]);
        let mut pending = vec![(vol.root(), String::new())];
        while let Some((dir, path)) = pending.pop() {
            for child in vol.children(dir).unwrap() {
                let child_path = join(&path, &child.name);
                if child.is_directory {
                    seen_dirs.insert(child_path.clone());
                    pending.push((child.id, child_path));
                } else {
                    seen_files.insert(child_path.clone());
                    let expected = m
                        .files
                        .get(&child_path)
                        .unwrap_or_else(|| panic!("{wher}: unexpected file {child_path}"));
                    let actual = read_all(vol, child.id);
                    assert!(
                        *expected == actual,
                        "{wher}: contents of {child_path} differ ({} vs {} bytes)",
                        expected.len(),
                        actual.len()
                    );
                }
            }
        }
        assert_eq!(
            seen_files,
            m.files.keys().cloned().collect::<HashSet<_>>(),
            "{wher}: file lists differ"
        );
        assert_eq!(seen_dirs, m.dirs, "{wher}: directory lists differ");
    }
}

fn steps() -> usize {
    std::env::var("FREEXPLORER_FUZZ_STEPS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1500)
}

fn seeds() -> u64 {
    std::env::var("FREEXPLORER_FUZZ_SEEDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(6)
}

#[test]
fn random_operations_match_the_model() {
    for seed in 1..=seeds() {
        // the big one has 4K clusters and a 32 bit FAT, the small one 16K clusters and a 16 bit FAT
        let big = seed % 2 == 0;
        let (device, mut volume) = if big {
            create(2 << 30, 8, Flavor::Xbox360)
        } else {
            create(96 << 20, 0x20, Flavor::Xbox360)
        };
        let mut m = model::Model::new();
        let mut rng = Rng::new(seed);

        for step in 1..=steps() {
            model::step(&mut volume, &mut m, &mut rng, true, 1_500_000);
            if step % 150 == 0 {
                model::compare(&mut volume, &m, &format!("seed {seed}, step {step}"));
            }
            if step % 500 == 0 {
                volume = reopen(&device, volume);
                model::compare(&mut volume, &m, &format!("seed {seed}, reopened at step {step}"));
            }
        }
        assert_clean(&mut volume);
    }
}

fn fresh_image() -> Arc<MemoryDevice> {
    let device = Arc::new(MemoryDevice::new(24 << 20));
    let shared: Device = device.clone();
    format(
        &shared,
        0,
        24 << 20,
        &FormatOptions {
            volume_id: Some(1),
            ..Default::default()
        },
        |_| {},
    )
    .unwrap();
    device
}

/// Power cut simulation. Replay the first N writes of a busy session onto a fresh image for
/// lots of values of N and make sure the result is always a volume that opens, lists, and
/// has no damage beyond some leaked clusters.
#[test]
fn every_prefix_of_the_writes_is_a_usable_volume() {
    for seed in 1..=4u64 {
        let image: Device = fresh_image();
        let live = Arc::new(JournalDevice::new(image));
        {
            let shared: Device = live.clone();
            let mut volume = FatxVolume::open(shared, true).unwrap();
            let mut m = model::Model::new();
            let mut rng = Rng::new(seed);
            for _ in 0..120 {
                model::step(&mut volume, &mut m, &mut rng, false, 200_000);
            }
            volume.flush().unwrap();
        }

        let writes = live.writes.lock().unwrap().clone();
        let replica = fresh_image();
        let mut looked_at = 0;
        for n in 0..=writes.len() {
            if n > 0 {
                replica.write_at(writes[n - 1].0, &writes[n - 1].1).unwrap();
            }
            // look at every state early on, then every few writes
            if n > 80 && n % 5 != 0 && n != writes.len() {
                continue;
            }

            let shared: Device = replica.clone();
            let mut seen = FatxVolume::open(shared, false).unwrap();
            let report = seen.check(false, |_| {}).unwrap();
            for issue in &report.issues {
                let leak = issue.message.contains("belong to nothing")
                    || issue.message.contains("more clusters than the size needs");
                assert!(
                    issue.severity != Severity::Error && leak,
                    "after {n} of {} writes: {:?}: {}",
                    writes.len(),
                    issue.severity,
                    issue.message
                );
            }
            looked_at += 1;
        }
        assert!(looked_at > 50, "the test didn't look at enough states to mean anything");
    }
}

/// The drive as it could be after a power cut when it has a write cache: everything up to the
/// last flush before the cut is on it, and of what was written since, some made it and some
/// didn't, in no particular order, and one of those may be only partly there.
fn cut_image(writes: &[(u64, Vec<u8>)], flushed: usize, rng: &mut Rng) -> Arc<MemoryDevice> {
    let replica = fresh_image();
    for (offset, bytes) in &writes[..flushed] {
        replica.write_at(*offset, bytes).unwrap();
    }
    let mut late: Vec<&(u64, Vec<u8>)> = writes[flushed..].iter().filter(|_| rng.below(2) == 0).collect();
    for i in (1..late.len()).rev() {
        late.swap(i, rng.below(i + 1));
    }
    for (n, (offset, bytes)) in late.iter().enumerate() {
        let mut bytes = bytes.clone();
        if n + 1 == late.len() && bytes.len() > 512 && rng.below(3) == 0 {
            // torn: only the first whole sectors of it got there
            bytes.truncate(rng.range(1, bytes.len() / 512) * 512);
        }
        replica.write_at(*offset, &bytes).unwrap();
    }
    replica
}

/// Power cut simulation for a drive that reorders and loses writes it hasn't been asked to
/// make permanent. Anything that was flushed has to survive whatever happens to what came after,
/// and the volume has to open. What was only just made, and not flushed, may be left damaged (a
/// folder whose entry got there and whose contents didn't), but the damage stays in it: nothing
/// that was already there is touched.
#[test]
fn what_was_flushed_survives_a_cut_that_loses_later_writes_in_any_order() {
    let mut states_with_errors = 0;
    let mut files_kept = 0;
    for seed in 1..=5u64 {
        let live = Arc::new(JournalDevice::new(fresh_image()));
        let (kept, flushed) = {
            let shared: Device = live.clone();
            let mut volume = FatxVolume::open(shared, true).unwrap();
            let mut m = model::Model::new();
            let mut rng = Rng::new(seed);
            for _ in 0..80 {
                model::step(&mut volume, &mut m, &mut rng, false, 200_000);
            }
            volume.flush().unwrap();
            let flushed = live.writes.lock().unwrap().len();
            let kept = m.files.clone();
            // afterwards only new things are made, in a new folder
            let dir = volume.create_directory(volume.root(), "Late").unwrap();
            for n in 0..6u64 {
                let file = volume.create_file(dir, &format!("new{n}.bin")).unwrap();
                volume
                    .write(file, 0, &random_bytes(40_000 + 10_000 * n as usize, seed * 10 + n))
                    .unwrap();
            }
            volume.flush().unwrap();
            (kept, flushed)
        };
        let writes = live.writes.lock().unwrap().clone();
        assert!(writes.len() > flushed + 6, "the late activity wrote nothing");
        files_kept += kept.len();
        let mut rng = Rng::new(seed + 1000);
        for round in 0..40 {
            let replica = cut_image(&writes, flushed, &mut rng);
            let shared: Device = replica.clone();
            let mut seen = FatxVolume::open(shared, false)
                .unwrap_or_else(|e| panic!("seed {seed} round {round}: the volume doesn't open: {e}"));
            for (path, data) in &kept {
                let node = seen
                    .find(path)
                    .unwrap()
                    .unwrap_or_else(|| panic!("seed {seed} round {round}: {path} is gone"));
                assert!(
                    read_all(&mut seen, node) == *data,
                    "seed {seed} round {round}: {path} was changed"
                );
            }
            let report = seen.check(false, |_| {}).unwrap();
            if report.errors() > 0 {
                states_with_errors += 1;
            }
            for issue in report.issues.iter().filter(|i| i.severity == Severity::Error) {
                assert!(
                    issue.message.starts_with("\\Late"),
                    "seed {seed} round {round}: damage outside what was made after the flush: {}",
                    issue.message
                );
            }
        }
    }
    // not every cut hurts, and the files that had to survive weren't just a few
    assert!(states_with_errors < 200, "{states_with_errors} of 200");
    assert!(
        files_kept >= 10,
        "only {files_kept} files had to survive, which says little"
    );
}

/// A cut in the middle of a file write must not leave a directory entry pointing to an
/// incomplete cluster chain. Lost clusters are acceptable warnings; structural errors are not.
#[test]
fn interrupted_file_writes_remain_fsck_recoverable() {
    let image: Device = fresh_image();
    let live = Arc::new(JournalDevice::new(image));
    {
        let shared: Device = live.clone();
        let mut volume = FatxVolume::open(shared, true).unwrap();
        let file = volume.create_file(volume.root(), "power-cut.bin").unwrap();
        let data = random_bytes(900_000, 0xC0FFEE);
        volume.write(file, 0, &data).unwrap();
        volume.flush().unwrap();
    }

    let writes = live.writes.lock().unwrap().clone();
    assert!(writes.len() >= 2, "test should include data/FAT and directory writes");
    for prefix in 0..=writes.len() {
        let replica = fresh_image();
        for (offset, bytes) in writes.iter().take(prefix) {
            replica.write_at(*offset, bytes).unwrap();
        }
        let shared: Device = replica.clone();
        let mut recovered = FatxVolume::open(shared, false).unwrap();
        let report = recovered.check(false, |_| {}).unwrap();
        assert_eq!(
            report.errors(),
            0,
            "fsck found structural damage after replaying {prefix} of {} writes: {:?}",
            writes.len(),
            report.issues.iter().map(|i| &i.message).collect::<Vec<_>>()
        );
    }
}

/// The finished image has to be exactly what a replay of the whole journal produces.
#[test]
fn the_journal_covers_every_write() {
    let inner = fresh_image();
    let live = Arc::new(JournalDevice::new(inner.clone()));
    {
        let shared: Device = live.clone();
        let mut volume = FatxVolume::open(shared, true).unwrap();
        let mut m = model::Model::new();
        let mut rng = Rng::new(77);
        for _ in 0..60 {
            model::step(&mut volume, &mut m, &mut rng, false, 100_000);
        }
    }

    let replica = fresh_image();
    for (offset, data) in live.writes.lock().unwrap().iter() {
        replica.write_at(*offset, data).unwrap();
    }
    for pos in (0..24u64 << 20).step_by(1 << 20) {
        assert!(
            read_vec(inner.as_ref(), pos, 1 << 20).unwrap() == read_vec(replica.as_ref(), pos, 1 << 20).unwrap(),
            "images differ in the megabyte at {pos}"
        );
    }
}

// ---- finding things by number ----

#[test]
fn a_node_can_be_found_again_by_its_number() {
    let device = Arc::new(MemoryDevice::new(64 << 20));
    let shared: Device = device.clone();
    format(&shared, 0, shared.len(), &FormatOptions::default(), |_| {}).unwrap();
    let mut vol = open(&device);

    let dir = vol.create_directory(vol.root(), "Games").unwrap();
    let file = vol.create_file(dir, "a.bin").unwrap();

    assert_eq!(vol.node_at(vol.root().index()), Some(vol.root()));
    assert_eq!(vol.node_at(file.index()), Some(file));
    assert_eq!(vol.node_at(9999), None);
    assert_eq!(vol.parent_of(file), Some(dir));
    assert_eq!(vol.parent_of(dir), Some(vol.root()));
    assert_eq!(vol.parent_of(vol.root()), None);

    vol.delete(file).unwrap();
    assert_eq!(vol.node_at(file.index()), None, "a deleted node is gone");
}

/// Heavier use than the tests above, the kind that has found problems in other FATX programs:
/// many files of awkward sizes, a lot of entries in one place, and files that grow in turns so
/// that their clusters end up interleaved.
mod stress {
    use super::*;

    fn content_of(index: usize, size: usize) -> Vec<u8> {
        random_bytes(size, 0x5EED + index as u64)
    }

    fn clusters_for(size: usize, cluster: u64) -> u64 {
        (size as u64).div_ceil(cluster)
    }

    fn assert_files_are(vol: &mut FatxVolume, folder: &str, files: &[(usize, usize)]) {
        for &(index, size) in files {
            let file = vol.resolve(&format!("{folder}\\ent{index}")).unwrap();
            assert_eq!(vol.info(file).size, size as u64, "size of ent{index}");
            assert!(read_all(vol, file) == content_of(index, size), "content of ent{index}");
        }
    }

    #[test]
    fn a_hundred_files_of_odd_sizes_take_exactly_the_clusters_they_need() {
        let (device, mut volume) = create(256 << 20, 0x20, Flavor::Xbox360);
        let cluster = volume.cluster_size() as u64;
        let root = volume.root();
        let folder = volume.create_directory(root, "test").unwrap();
        let free_before = volume.free_bytes();

        // between 1 KiB and 1000 KiB plus 256 bytes, so hardly any is a whole number of clusters
        let mut rng = Rng::new(0xFA7);
        let mut files: Vec<(usize, usize)> = Vec::new();
        for index in 0..100 {
            let size = rng.range(1, 1001) * 1024 + 256;
            let file = volume.create_file(folder, &format!("ent{index}")).unwrap();
            volume.write(file, 0, &content_of(index, size)).unwrap();
            assert_eq!(volume.info(file).size, size as u64);
            files.push((index, size));
        }
        let needed: u64 = files.iter().map(|&(_, size)| clusters_for(size, cluster)).sum();
        assert_eq!(free_before - volume.free_bytes(), needed * cluster);
        assert_files_are(&mut volume, "test", &files);

        // what the counter says is what a walk through the FAT finds on the volume afterwards
        let counted = volume.free_bytes();
        volume.flush().unwrap();
        let mut volume = reopen(&device, volume);
        assert_eq!(volume.free_bytes(), counted);
        assert_files_are(&mut volume, "test", &files);
        assert_clean(&mut volume);

        // every other file goes, and gives back exactly its clusters
        let folder = volume.resolve("test").unwrap();
        let mut given_back = 0;
        for &(index, size) in files.iter().filter(|(index, _)| index % 2 == 1) {
            let file = volume.find_child(folder, &format!("ent{index}")).unwrap().unwrap();
            volume.delete(file).unwrap();
            given_back += clusters_for(size, cluster);
        }
        assert_eq!(volume.free_bytes(), counted + given_back * cluster);
        files.retain(|(index, _)| index % 2 == 0);

        // and the holes get used by new files, which then have chains in several pieces
        for index in 100..150 {
            let size = rng.range(1, 1001) * 1024 + 256;
            let file = volume.create_file(folder, &format!("ent{index}")).unwrap();
            volume.write(file, 0, &content_of(index, size)).unwrap();
            files.push((index, size));
        }
        assert_files_are(&mut volume, "test", &files);
        assert_clean(&mut volume);

        volume.flush().unwrap();
        let mut volume = reopen(&device, volume);
        assert_files_are(&mut volume, "test", &files);
        assert_clean(&mut volume);
        let used: u64 = files.iter().map(|&(_, size)| clusters_for(size, cluster)).sum();
        // the files, the folder that holds them, and the root, which fits in a cluster each
        assert_eq!(volume.total_bytes() - volume.free_bytes(), (used + 2) * cluster);
    }

    #[test]
    fn a_thousand_and_twenty_four_entries_in_one_folder_survive_a_reopen() {
        let (device, mut volume) = create(64 << 20, 0x20, Flavor::Xbox360);
        let root = volume.root();

        // created in a shuffled order, so the folder isn't just filled front to back
        let mut order: Vec<usize> = (0..1024).collect();
        let mut rng = Rng::new(1024);
        for i in (1..order.len()).rev() {
            order.swap(i, rng.below(i + 1));
        }
        for &i in &order {
            let file = volume.create_file(root, &format!("ent{i}")).unwrap();
            volume.write(file, 0, format!("TEST {i}\n").as_bytes()).unwrap();
        }
        assert_eq!(volume.children(root).unwrap().len(), 1024);

        volume.flush().unwrap();
        let mut volume = reopen(&device, volume);
        let root = volume.root();
        let mut names: Vec<String> = volume.children(root).unwrap().into_iter().map(|c| c.name).collect();
        assert_eq!(names.len(), 1024);
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 1024, "a name showed up twice");
        for i in 0..1024 {
            let file = volume
                .find_child(root, &format!("ent{i}"))
                .unwrap()
                .unwrap_or_else(|| panic!("ent{i} is gone"));
            assert_eq!(read_all(&mut volume, file), format!("TEST {i}\n").as_bytes());
        }
        let report = volume.check(false, |_| {}).unwrap();
        assert!(report.is_clean());
        assert_eq!(report.files, 1024);
    }

    #[test]
    fn a_folder_that_loses_most_of_its_entries_and_fills_up_again_stays_sound() {
        let (device, mut volume) = create(64 << 20, 0x20, Flavor::Xbox360);
        let root = volume.root();
        for i in 0..1024 {
            let file = volume.create_file(root, &format!("first{i}")).unwrap();
            volume.write(file, 0, &[i as u8; 100]).unwrap();
        }
        for i in 0..1024 {
            if i % 8 != 0 {
                let file = volume.find_child(root, &format!("first{i}")).unwrap().unwrap();
                volume.delete(file).unwrap();
            }
        }
        // the freed slots are used again before the folder grows
        for i in 0..896 {
            let file = volume.create_file(root, &format!("second{i}")).unwrap();
            volume.write(file, 0, &[(i % 251) as u8; 50]).unwrap();
        }
        volume.flush().unwrap();
        let mut volume = reopen(&device, volume);
        let root = volume.root();
        assert_eq!(volume.children(root).unwrap().len(), 128 + 896);
        for i in (0..1024).step_by(8) {
            let file = volume.find_child(root, &format!("first{i}")).unwrap().unwrap();
            assert_eq!(read_all(&mut volume, file), vec![i as u8; 100]);
        }
        for i in 0..896 {
            let file = volume.find_child(root, &format!("second{i}")).unwrap().unwrap();
            assert_eq!(read_all(&mut volume, file), vec![(i % 251) as u8; 50]);
        }
        assert_clean(&mut volume);
    }

    #[test]
    fn files_that_grow_in_turns_end_up_interleaved_and_still_read_back() {
        let (device, mut volume) = create(128 << 20, 0x20, Flavor::Xbox360);
        let root = volume.root();
        let mut rng = Rng::new(0xC0FFEE);
        let mut expected: Vec<Vec<u8>> = vec![Vec::new(); 5];
        let files: Vec<_> = (0..5)
            .map(|n| volume.create_file(root, &format!("m{n}")).unwrap())
            .collect();

        // each round, every file gets a piece of an awkward size added at its end
        for round in 0..60 {
            for (n, &file) in files.iter().enumerate() {
                let piece = random_bytes(rng.range(1, 70_000), (round * 5 + n) as u64);
                volume.write(file, expected[n].len() as u64, &piece).unwrap();
                expected[n].extend_from_slice(&piece);
            }
            if round % 10 == 9 {
                // reading while the others are still being written
                for (n, &file) in files.iter().enumerate() {
                    assert!(read_all(&mut volume, file) == expected[n], "m{n} in round {round}");
                }
            }
        }

        // one is cut short and another written over in the middle, which frees and keeps clusters
        let half = expected[2].len() / 2;
        volume.set_length(files[2], half as u64).unwrap();
        expected[2].truncate(half);
        let patch = random_bytes(200_000, 7);
        let at = expected[3].len() / 3;
        volume.write(files[3], at as u64, &patch).unwrap();
        expected[3][at..at + patch.len()].copy_from_slice(&patch);

        volume.flush().unwrap();
        let mut volume = reopen(&device, volume);
        for (n, wanted) in expected.iter().enumerate() {
            let file = volume.resolve(&format!("m{n}")).unwrap();
            assert!(&read_all(&mut volume, file) == wanted, "m{n} after a reopen");
        }
        assert_clean(&mut volume);
    }
}

/// What `repair` does about each kind of damage. The damage is made by hand, on a volume that
/// was fine, so what the result has to be is known.
mod repairs {
    use super::*;

    const CS: usize = 4096;

    fn safe(p: &Proposal) -> bool {
        p.safe
    }

    fn everything(_: &Proposal) -> bool {
        true
    }

    fn nothing(_: &Proposal) -> bool {
        false
    }

    fn only(kinds: &'static [ProposalKind]) -> impl FnMut(&Proposal) -> bool {
        move |p| kinds.contains(&p.kind)
    }

    fn small() -> (Arc<MemoryDevice>, FatxVolume) {
        create(8 << 20, 8, Flavor::Xbox360)
    }

    fn file_in(vol: &mut FatxVolume, parent: NodeId, name: &str, size: usize, seed: u64) -> (NodeId, Vec<u8>) {
        let id = vol.create_file(parent, name).unwrap();
        let data = random_bytes(size, seed);
        vol.write(id, 0, &data).unwrap();
        (id, data)
    }

    fn first_of(vol: &FatxVolume, id: NodeId) -> u32 {
        vol.info(id).first_cluster
    }

    /// The clusters of a chain, in order, as the FAT has them.
    fn chain(vol: &mut FatxVolume, first: u32) -> Vec<u32> {
        let mut clusters = vec![first];
        loop {
            let next = vol.fat.get(*clusters.last().unwrap()).unwrap();
            if next >= vol.geometry.end_threshold() {
                return clusters;
            }
            clusters.push(next);
            assert!(clusters.len() < 100_000, "a chain that doesn't end");
        }
    }

    fn chain_of(vol: &mut FatxVolume, id: NodeId) -> Vec<u32> {
        let first = vol.info(id).first_cluster;
        chain(vol, first)
    }

    /// Takes the entry out of its directory and leaves the chain it pointed at behind.
    fn forget(device: &Arc<MemoryDevice>, vol: &mut FatxVolume, id: NodeId) {
        vol.flush().unwrap();
        let parent = vol.nodes[id.0].parent.unwrap();
        let at = vol.slot_offset(parent, vol.nodes[id.0].slot);
        device.write_at(at, &[0xE5]).unwrap();
    }

    fn point_at(vol: &mut FatxVolume, id: NodeId, cluster: u32) {
        vol.nodes[id.0].first_cluster = cluster;
        vol.write_entry(id).unwrap();
    }

    fn read_at_path(vol: &mut FatxVolume, path: &str) -> Vec<u8> {
        let id = vol.resolve(path).unwrap();
        read_all(vol, id)
    }

    /// Compares bytes, and says where they differ instead of printing all of them.
    fn assert_same(got: &[u8], want: &[u8], what: &str) {
        if got != want {
            let first = got.iter().zip(want).position(|(a, b)| a != b);
            panic!(
                "{what}: {} bytes against {} bytes, the first difference is at {first:?}",
                got.len(),
                want.len()
            );
        }
    }

    fn messages(report: &FsckReport) -> String {
        report
            .issues
            .iter()
            .map(|i| format!("{:?}: {}", i.severity, i.message))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// A second repair finds nothing to ask about.
    fn assert_nothing_left(vol: &mut FatxVolume) {
        let again = vol.repair(|p| panic!("asked again: {p:?}"), |_| {}).unwrap();
        assert_eq!(again.fixed, 0);
        assert!(again.after.is_clean(), "{}", messages(&again.after));
    }

    // ---- leaked clusters ----

    #[test]
    fn a_leaked_chain_is_moved_to_a_folder_with_its_data() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (_, kept) = file_in(&mut volume, root, "keep.bin", 5000, 1);
        let (lost, data) = file_in(&mut volume, root, "lost.bin", 3 * CS + 100, 2);
        forget(&device, &mut volume, lost);
        let mut volume = reopen(&device, volume);
        assert_eq!(volume.check(false, |_| {}).unwrap().orphan_clusters, 4);

        let done = volume.repair(safe, |_| {}).unwrap();
        assert_eq!((done.moved_files, done.moved_clusters, done.freed_clusters), (1, 4, 0));
        assert_eq!(done.moved_to.as_deref(), Some("\\lost_found"));
        assert_eq!((done.fixed, done.declined), (1, 0));
        assert!(done.after.is_clean(), "{}", messages(&done.after));

        let found = volume.resolve("lost_found\\FILE000").unwrap();
        assert_eq!(volume.info(found).size, 4 * CS as u64);
        assert_same(&read_all(&mut volume, found)[..data.len()], &data, "found");
        assert_same(&read_at_path(&mut volume, "keep.bin"), &kept, "keep.bin");
        assert_nothing_left(&mut volume);
    }

    #[test]
    fn several_leaked_chains_become_numbered_files() {
        let (device, mut volume) = small();
        let root = volume.root();
        let mut lost = Vec::new();
        for (i, size) in [100, 3 * CS, 2 * CS + 1].into_iter().enumerate() {
            let (id, data) = file_in(&mut volume, root, &format!("l{i}"), size, 10 + i as u64);
            lost.push((id, data));
        }
        for (id, _) in &lost {
            forget(&device, &mut volume, *id);
        }
        let mut volume = reopen(&device, volume);

        let done = volume.repair(safe, |_| {}).unwrap();
        assert_eq!((done.moved_files, done.moved_clusters), (3, 1 + 3 + 3));
        assert!(done.after.is_clean(), "{}", messages(&done.after));
        for (i, (_, data)) in lost.iter().enumerate() {
            let found = volume.resolve(&format!("lost_found\\FILE00{i}")).unwrap();
            assert_same(&read_all(&mut volume, found)[..data.len()], data, "FILE00{i}");
        }
        assert_nothing_left(&mut volume);
    }

    #[test]
    fn numbering_goes_on_after_the_files_already_in_the_folder() {
        let (device, mut volume) = small();
        let root = volume.root();
        let folder = volume.create_directory(root, LOST_FOUND).unwrap();
        volume.create_file(folder, "FILE000").unwrap();
        volume.create_file(folder, "file007").unwrap();
        volume.create_file(folder, "notes.txt").unwrap();
        let (lost, data) = file_in(&mut volume, root, "lost.bin", 700, 3);
        forget(&device, &mut volume, lost);
        let mut volume = reopen(&device, volume);

        let done = volume.repair(safe, |_| {}).unwrap();
        assert_eq!(done.moved_files, 1);
        let found = volume.resolve("lost_found\\FILE008").unwrap();
        assert_same(&read_all(&mut volume, found)[..data.len()], &data, "found");
        assert!(done.after.is_clean(), "{}", messages(&done.after));
    }

    #[test]
    fn a_file_in_the_way_of_the_folder_name_gets_the_next_name() {
        let (device, mut volume) = small();
        let root = volume.root();
        volume.create_file(root, LOST_FOUND).unwrap();
        let (lost, data) = file_in(&mut volume, root, "lost.bin", 700, 3);
        forget(&device, &mut volume, lost);
        let mut volume = reopen(&device, volume);

        let done = volume.repair(safe, |_| {}).unwrap();
        assert_eq!(done.moved_to.as_deref(), Some("\\lost_found2"));
        let found = volume.resolve("lost_found2\\FILE000").unwrap();
        assert_same(&read_all(&mut volume, found)[..data.len()], &data, "found");
    }

    #[test]
    fn turning_the_move_down_changes_nothing() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (lost, _) = file_in(&mut volume, root, "lost.bin", 3 * CS, 4);
        forget(&device, &mut volume, lost);
        let mut volume = reopen(&device, volume);
        let free = volume.free_bytes();

        let done = volume.repair(nothing, |_| {}).unwrap();
        assert_eq!(
            (done.fixed, done.declined, done.moved_files, done.freed_clusters),
            (0, 1, 0, 0)
        );
        assert_eq!(done.after.orphan_clusters, 3);
        assert!(messages(&done.after).contains("3 clusters are marked used but belong to nothing"));
        assert!(volume.find("lost_found").unwrap().is_none());
        assert_eq!(volume.free_bytes(), free);
    }

    #[test]
    fn releasing_is_the_second_question_and_never_the_safe_one() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (lost, _) = file_in(&mut volume, root, "lost.bin", 3 * CS, 4);
        forget(&device, &mut volume, lost);
        let mut volume = reopen(&device, volume);
        let free = volume.free_bytes();

        let mut asked = Vec::new();
        let done = volume
            .repair(
                |p| {
                    asked.push((p.kind, p.safe, p.alternative));
                    p.kind == ProposalKind::FreeLeakedChains
                },
                |_| {},
            )
            .unwrap();
        assert_eq!(
            asked,
            [
                (ProposalKind::MoveLeakedChains, true, false),
                (ProposalKind::FreeLeakedChains, false, true)
            ]
        );
        assert_eq!((done.freed_clusters, done.moved_files), (3, 0));
        assert_eq!(volume.free_bytes(), free + 3 * CS as u64);
        assert!(done.after.is_clean(), "{}", messages(&done.after));
        assert!(volume.find("lost_found").unwrap().is_none());
    }

    #[test]
    fn a_leaked_loop_is_cut_open_and_moved() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (lost, data) = file_in(&mut volume, root, "lost.bin", 5 * CS, 5);
        let clusters = chain_of(&mut volume, lost);
        forget(&device, &mut volume, lost);
        let eoc_slot = *clusters.last().unwrap();
        volume.set_fat(eoc_slot, clusters[0]).unwrap();
        volume.flush().unwrap();
        let mut volume = reopen(&device, volume);

        let done = volume.repair(safe, |_| {}).unwrap();
        assert_eq!((done.moved_files, done.moved_clusters), (1, 5));
        assert!(done.after.is_clean(), "{}", messages(&done.after));
        let found = volume.resolve("lost_found\\FILE000").unwrap();
        assert_same(&read_all(&mut volume, found), &data, "found");
        assert_eq!(chain_of(&mut volume, found), clusters);
    }

    #[test]
    fn a_leaked_chain_that_runs_into_a_file_is_ended_before_it() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (kept, kept_data) = file_in(&mut volume, root, "keep.bin", 4 * CS, 6);
        let kept_chain = chain_of(&mut volume, kept);
        let (lost, lost_data) = file_in(&mut volume, root, "lost.bin", 3 * CS, 7);
        let lost_chain = chain_of(&mut volume, lost);
        forget(&device, &mut volume, lost);
        // its last cluster now goes on into the middle of the file that stays
        volume.set_fat(*lost_chain.last().unwrap(), kept_chain[2]).unwrap();
        volume.flush().unwrap();
        let mut volume = reopen(&device, volume);

        let done = volume.repair(safe, |_| {}).unwrap();
        assert_eq!((done.moved_files, done.moved_clusters), (1, 3));
        assert!(done.after.is_clean(), "{}", messages(&done.after));
        let found = volume.resolve("lost_found\\FILE000").unwrap();
        assert_same(&read_all(&mut volume, found), &lost_data, "found");
        assert_same(&read_at_path(&mut volume, "keep.bin"), &kept_data, "keep.bin");
        let kept = volume.resolve("keep.bin").unwrap();
        assert_eq!(chain_of(&mut volume, kept), kept_chain);
    }

    #[test]
    fn a_chain_longer_than_a_file_can_be_comes_out_in_pieces() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (lost, _) = file_in(&mut volume, root, "lost.bin", 7 * CS, 8);
        let clusters = chain_of(&mut volume, lost);
        forget(&device, &mut volume, lost);
        let mut volume = reopen(&device, volume);

        let found = volume.analyse(&mut |_| {}).unwrap();
        let (bits, leaked) = volume.orphan_bitmap(&found.owned).unwrap();
        assert_eq!(leaked, 7);
        let pieces = volume.leaked_pieces(&bits, 3).unwrap();
        let shape: Vec<(u32, u32, u64, bool)> = pieces.iter().map(|p| (p.first, p.last, p.length, p.cut)).collect();
        assert_eq!(
            shape,
            [
                (clusters[0], clusters[2], 3, true),
                (clusters[3], clusters[5], 3, true),
                (clusters[6], clusters[6], 1, false)
            ]
        );
    }

    #[test]
    fn leaked_clusters_are_left_alone_while_errors_remain() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (hidden, _) = file_in(&mut volume, root, "hidden.bin", 1024, 9);
        let first = first_of(&volume, hidden);
        let at = volume.slot_offset(root, volume.nodes[hidden.0].slot);
        volume.flush().unwrap();
        // an entry with an impossible name length makes the whole directory unreadable, and the
        // way out of that is turned down, so the error stays
        device.write_at(at, &[0xFE]).unwrap();
        let mut volume = reopen(&device, volume);

        let done = volume
            .repair(|p| p.kind != ProposalKind::MarkBadEntries, |_| {})
            .unwrap();
        assert_eq!((done.moved_files, done.freed_clusters, done.fixed), (0, 0, 0));
        assert!(done.after.errors() > 0);
        assert_ne!(volume.fat.get(first).unwrap(), 0, "the cluster was released");
        assert!(done.notes.iter().any(|n| n.contains("left alone")), "{:?}", done.notes);
    }

    #[test]
    fn a_volume_with_nothing_wrong_isnt_written_to_or_asked_about() {
        let inner = Arc::new(MemoryDevice::new(8 << 20));
        let shared: Device = inner.clone();
        crate::fatx::format(
            &shared,
            0,
            8 << 20,
            &FormatOptions {
                flavor: Flavor::Xbox360,
                sectors_per_cluster: 8,
                volume_id: Some(1),
                label: None,
            },
            |_| {},
        )
        .unwrap();
        let mut setup = FatxVolume::open(shared.clone(), true).unwrap();
        let root = setup.root();
        file_in(&mut setup, root, "a.bin", 9000, 1);
        let folder = setup.create_directory(root, "d").unwrap();
        file_in(&mut setup, folder, "b.bin", 100, 2);
        setup.close().unwrap();

        let recorder = Arc::new(RecordingDevice::new(shared));
        let device: Device = recorder.clone();
        let mut volume = FatxVolume::open(device, true).unwrap();
        let done = volume.repair(|p| panic!("asked: {p:?}"), |_| {}).unwrap();
        assert_eq!(
            (done.fixed, done.declined, done.moved_files, done.freed_clusters),
            (0, 0, 0, 0)
        );
        assert!(done.after.is_clean());
        assert_eq!(recorder.lowest_write(), u64::MAX, "something was written");
    }

    #[test]
    fn a_volume_that_cant_be_written_cant_be_repaired() {
        let (device, volume) = small();
        drop(volume);
        let shared: Device = device.clone();
        let mut read_only = FatxVolume::open(shared, false).unwrap();
        assert!(read_only.repair(everything, |_| {}).is_err());
    }

    // ---- chains that go wrong ----

    #[test]
    fn a_loop_in_a_chain_is_cut_where_it_closes() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (file, data) = file_in(&mut volume, root, "f.bin", 6 * CS - 10, 11);
        let clusters = chain_of(&mut volume, file);
        volume.set_fat(clusters[5], clusters[1]).unwrap();
        volume.flush().unwrap();
        let mut volume = reopen(&device, volume);
        assert!(volume.check(false, |_| {}).unwrap().errors() > 0);

        let done = volume.repair(safe, |_| {}).unwrap();
        assert!(done.after.is_clean(), "{}", messages(&done.after));
        // cutting it where it closes puts the chain back as it was
        assert_same(&read_at_path(&mut volume, "f.bin"), &data, "f.bin");
        assert_eq!(done.moved_files, 0);
        assert_nothing_left(&mut volume);
    }

    #[test]
    fn a_chain_that_runs_into_a_free_cluster_is_cut_before_it_and_the_rest_is_kept() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (file, data) = file_in(&mut volume, root, "f.bin", 4 * CS, 12);
        let clusters = chain_of(&mut volume, file);
        // the third cluster is released while the chain still goes through it
        volume.set_fat(clusters[2], 0).unwrap();
        volume.flush().unwrap();
        let mut volume = reopen(&device, volume);

        let done = volume.repair(safe, |_| {}).unwrap();
        assert!(done.after.is_clean(), "{}", messages(&done.after));
        let id = volume.resolve("f.bin").unwrap();
        assert_eq!(volume.info(id).size, 2 * CS as u64);
        assert_same(&read_all(&mut volume, id), &data[..2 * CS], "f.bin");
        // the cluster that was released isn't made part of the file to get it out of trouble
        assert!(!chain_of(&mut volume, id).contains(&clusters[2]));
        // the fourth one still held data, and it is in the folder
        assert_eq!((done.moved_files, done.moved_clusters), (1, 1));
        let found = volume.resolve("lost_found\\FILE000").unwrap();
        assert_same(&read_all(&mut volume, found)[..CS], &data[3 * CS..], "FILE000");
        assert_nothing_left(&mut volume);
    }

    #[test]
    fn a_chain_that_starts_on_a_free_cluster_makes_an_empty_file() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (file, _) = file_in(&mut volume, root, "f.bin", 2 * CS, 13);
        let clusters = chain_of(&mut volume, file);
        volume.set_fat(clusters[0], 0).unwrap();
        volume.flush().unwrap();
        let mut volume = reopen(&device, volume);

        let done = volume.repair(safe, |_| {}).unwrap();
        assert!(done.after.is_clean(), "{}", messages(&done.after));
        let id = volume.resolve("f.bin").unwrap();
        assert_eq!((volume.info(id).size, first_of(&volume, id)), (0, 0));
    }

    #[test]
    fn a_chain_that_points_outside_the_volume_is_cut_before_that() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (file, data) = file_in(&mut volume, root, "f.bin", 3 * CS, 14);
        let clusters = chain_of(&mut volume, file);
        let outside = volume.geometry.cluster_count + 10;
        volume.set_fat(clusters[0], outside).unwrap();
        volume.flush().unwrap();
        let mut volume = reopen(&device, volume);

        let done = volume.repair(safe, |_| {}).unwrap();
        assert!(done.after.is_clean(), "{}", messages(&done.after));
        assert_same(&read_at_path(&mut volume, "f.bin"), &data[..CS], "f.bin");
        assert_eq!((done.moved_files, done.moved_clusters), (1, 2));
        let found = volume.resolve("lost_found\\FILE000").unwrap();
        assert_same(&read_all(&mut volume, found), &data[CS..], "FILE000");
    }

    #[test]
    fn a_size_that_needs_more_than_the_chain_has_comes_down_to_what_it_holds() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (file, data) = file_in(&mut volume, root, "f.bin", 3 * CS, 15);
        volume.nodes[file.0].size = 10 * CS as u64;
        volume.write_entry(file).unwrap();
        volume.flush().unwrap();
        let mut volume = reopen(&device, volume);

        let done = volume.repair(safe, |_| {}).unwrap();
        assert_eq!(done.fixed, 1);
        assert!(done.after.is_clean(), "{}", messages(&done.after));
        assert_same(&read_at_path(&mut volume, "f.bin"), &data, "f.bin");
    }

    #[test]
    fn a_file_with_a_size_and_no_clusters_is_emptied_and_its_data_kept() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (file, data) = file_in(&mut volume, root, "f.bin", 2 * CS, 16);
        point_at(&mut volume, file, 0);
        volume.flush().unwrap();
        let mut volume = reopen(&device, volume);

        let done = volume.repair(safe, |_| {}).unwrap();
        assert!(done.after.is_clean(), "{}", messages(&done.after));
        let id = volume.resolve("f.bin").unwrap();
        assert_eq!(volume.info(id).size, 0);
        let found = volume.resolve("lost_found\\FILE000").unwrap();
        assert_same(&read_all(&mut volume, found), &data, "found");
    }

    #[test]
    fn a_folder_with_no_cluster_loses_only_its_entry() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (_, data) = file_in(&mut volume, root, "f.bin", 500, 17);
        let folder = volume.create_directory(root, "d").unwrap();
        point_at(&mut volume, folder, 0);
        volume.flush().unwrap();
        let mut volume = reopen(&device, volume);

        let done = volume.repair(safe, |_| {}).unwrap();
        assert!(done.after.is_clean(), "{}", messages(&done.after));
        assert!(volume.find("d").unwrap().is_none());
        assert_same(&read_at_path(&mut volume, "f.bin"), &data, "f.bin");
    }

    #[test]
    fn a_folder_whose_chain_breaks_keeps_what_it_held_in_the_folder_for_found_files() {
        let (device, mut volume) = create(8 << 20, 8, Flavor::Xbox360);
        let root = volume.root();
        let big = volume.create_directory(root, "big").unwrap();
        let mut files = Vec::new();
        // a folder has room for 64 entries in each of its clusters
        for i in 0..80 {
            let (_, data) = file_in(&mut volume, big, &format!("f{i}"), 300, 100 + i as u64);
            files.push(data);
        }
        let folder_chain = chain_of(&mut volume, big);
        assert_eq!(folder_chain.len(), 2);
        volume.set_fat(folder_chain[1], 0).unwrap();
        volume.flush().unwrap();
        let mut volume = reopen(&device, volume);

        let done = volume.repair(safe, |_| {}).unwrap();
        assert!(done.after.is_clean(), "{}", messages(&done.after));
        for (i, data) in files.iter().take(64).enumerate() {
            assert_same(
                &read_at_path(&mut volume, &format!("big\\f{i}"))[..300],
                data,
                &format!("f{i}"),
            );
        }
        // the sixteen whose entries were in the cluster that went are in the folder for found files
        assert_eq!(done.moved_files, 16);
        let mut found: Vec<Vec<u8>> = Vec::new();
        for n in 0..16 {
            let id = volume.resolve(&format!("lost_found\\FILE{n:03}")).unwrap();
            found.push(read_all(&mut volume, id)[..300].to_vec());
        }
        for data in &files[64..] {
            assert!(found.contains(data), "a file's data was lost");
        }
    }

    // ---- chains that are shared ----

    /// The device and the volume, what a.bin and b.bin held, and the clusters they had.
    type TwoFiles = (Arc<MemoryDevice>, FatxVolume, (Vec<u8>, Vec<u8>), (Vec<u32>, Vec<u32>));

    /// a.bin and b.bin, and then b.bin made to start where a.bin does.
    fn b_starts_where_a_does(spaces: (usize, usize)) -> TwoFiles {
        let (device, mut volume) = small();
        let root = volume.root();
        let (a, a_data) = file_in(&mut volume, root, "a.bin", spaces.0, 21);
        let (b, b_data) = file_in(&mut volume, root, "b.bin", spaces.1, 22);
        let a_chain = chain_of(&mut volume, a);
        let b_chain = chain_of(&mut volume, b);
        point_at(&mut volume, b, a_chain[0]);
        volume.flush().unwrap();
        let volume = reopen(&device, volume);
        (device, volume, (a_data, b_data), (a_chain, b_chain))
    }

    #[test]
    fn a_file_that_shares_a_chain_is_given_its_own_copy() {
        let (device, volume, (a_data, b_data), (a_chain, _)) = b_starts_where_a_does((CS + 500, CS + 500));
        let mut volume = volume;
        assert!(messages(&volume.check(false, |_| {}).unwrap()).contains("already used"));

        let mut asked = Vec::new();
        let done = volume
            .repair(
                |p| {
                    asked.push((p.kind, p.safe, p.alternative));
                    p.safe
                },
                |_| {},
            )
            .unwrap();
        assert_eq!(asked[0], (ProposalKind::CopySharedClusters, true, false));
        assert!(done.after.is_clean(), "{}", messages(&done.after));

        // both read what a.bin held, and a.bin still has its own clusters
        assert_same(&read_at_path(&mut volume, "a.bin"), &a_data, "a.bin");
        assert_same(&read_at_path(&mut volume, "b.bin"), &a_data, "b.bin");
        let a = volume.resolve("a.bin").unwrap();
        let b = volume.resolve("b.bin").unwrap();
        assert_eq!(chain_of(&mut volume, a), a_chain);
        let b_now = chain_of(&mut volume, b);
        assert!(
            b_now.iter().all(|c| !a_chain.contains(c)),
            "{b_now:?} shares with {a_chain:?}"
        );
        // what b.bin held before is in the folder
        let found = volume.resolve("lost_found\\FILE000").unwrap();
        assert_same(&read_all(&mut volume, found)[..b_data.len()], &b_data, "found");

        // the count of free space is what a look at the FAT finds
        let counted = volume.free_bytes();
        let volume = reopen(&device, volume);
        assert_eq!(volume.free_bytes(), counted);
        let mut volume = volume;
        assert_nothing_left(&mut volume);
    }

    #[test]
    fn a_chain_that_runs_into_the_middle_of_another_gets_a_copy_of_the_rest_of_it() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (a, a_data) = file_in(&mut volume, root, "a.bin", 4 * CS, 23);
        let (b, b_data) = file_in(&mut volume, root, "b.bin", 2 * CS, 24);
        let a_chain = chain_of(&mut volume, a);
        let b_chain = chain_of(&mut volume, b);
        // b.bin's first cluster goes on to the third cluster of a.bin
        volume.set_fat(b_chain[0], a_chain[2]).unwrap();
        volume.flush().unwrap();
        let mut volume = reopen(&device, volume);

        let done = volume.repair(safe, |_| {}).unwrap();
        assert_eq!(done.after.errors(), 0, "{}", messages(&done.after));
        assert_same(&read_at_path(&mut volume, "a.bin"), &a_data, "a.bin");
        let b_now = read_at_path(&mut volume, "b.bin");
        assert_same(&b_now[..CS], &b_data[..CS], "the start of b.bin");
        assert_same(&b_now[CS..], &a_data[2 * CS..3 * CS], "the rest of b.bin");
        // the one thing left is that the chain is longer than the size, which isn't touched by
        // answers that are safe to give
        assert_eq!(done.after.warnings(), 1, "{}", messages(&done.after));
    }

    #[test]
    fn the_copy_can_be_turned_down_for_cutting_the_chain_off() {
        let (_, mut volume, (a_data, b_data), _) = b_starts_where_a_does((CS + 500, CS + 500));
        let mut asked = Vec::new();
        let done = volume
            .repair(
                |p| {
                    asked.push((p.kind, p.alternative));
                    matches!(p.kind, ProposalKind::EmptyFile | ProposalKind::MoveLeakedChains)
                },
                |_| {},
            )
            .unwrap();
        assert_eq!(
            &asked[..2],
            [
                (ProposalKind::CopySharedClusters, false),
                (ProposalKind::EmptyFile, true)
            ]
        );
        assert!(done.after.is_clean(), "{}", messages(&done.after));
        assert_same(&read_at_path(&mut volume, "a.bin"), &a_data, "a.bin");
        let b = volume.resolve("b.bin").unwrap();
        assert_eq!(volume.info(b).size, 0);
        let found = volume.resolve("lost_found\\FILE000").unwrap();
        assert_same(&read_all(&mut volume, found)[..b_data.len()], &b_data, "found");
    }

    #[test]
    fn taking_the_entry_out_is_the_last_thing_offered_and_leaves_the_shared_clusters_alone() {
        let (_, mut volume, (a_data, _), (a_chain, _)) = b_starts_where_a_does((CS + 500, CS + 500));
        let mut asked = Vec::new();
        let done = volume
            .repair(
                |p| {
                    asked.push((p.kind, p.safe, p.alternative));
                    p.kind == ProposalKind::RemoveEntry || p.kind == ProposalKind::MoveLeakedChains
                },
                |_| {},
            )
            .unwrap();
        assert_eq!(
            &asked[..3],
            [
                (ProposalKind::CopySharedClusters, true, false),
                (ProposalKind::EmptyFile, false, true),
                (ProposalKind::RemoveEntry, false, true)
            ]
        );
        assert!(done.after.is_clean(), "{}", messages(&done.after));
        assert!(volume.find("b.bin").unwrap().is_none());
        assert_same(&read_at_path(&mut volume, "a.bin"), &a_data, "a.bin");
        let a = volume.resolve("a.bin").unwrap();
        assert_eq!(chain_of(&mut volume, a), a_chain);
    }

    #[test]
    fn without_room_for_a_copy_it_isnt_offered_and_the_reason_is_given() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (a, _) = file_in(&mut volume, root, "a.bin", 6 * CS, 25);
        let (b, _) = file_in(&mut volume, root, "b.bin", CS, 26);
        let room = volume.free_bytes() as usize;
        file_in(&mut volume, root, "filler.bin", room, 27);
        assert_eq!(volume.free_bytes(), 0);
        let a_first = first_of(&volume, a);
        point_at(&mut volume, b, a_first);
        volume.flush().unwrap();
        let mut volume = reopen(&device, volume);

        let mut asked = Vec::new();
        let done = volume
            .repair(
                |p| {
                    asked.push(p.kind);
                    matches!(p.kind, ProposalKind::EmptyFile | ProposalKind::MoveLeakedChains)
                },
                |_| {},
            )
            .unwrap();
        assert!(!asked.contains(&ProposalKind::CopySharedClusters), "{asked:?}");
        assert!(
            done.notes.iter().any(|n| n.contains("enough free space")),
            "{:?}",
            done.notes
        );
        let b = volume.resolve("b.bin").unwrap();
        assert_eq!(volume.info(b).size, 0);
        // with no free cluster there's nowhere to make the folder, which is said, and releasing
        // is offered instead and turned down
        assert!(
            done.notes.iter().any(|n| n.contains("couldn't make the folder")),
            "{:?}",
            done.notes
        );
        assert!(asked.contains(&ProposalKind::FreeLeakedChains));
        assert_eq!(done.after.errors(), 0, "{}", messages(&done.after));
    }

    // ---- chains that are longer than the size ----

    fn longer_than_its_size() -> (Arc<MemoryDevice>, FatxVolume, Vec<u8>) {
        let (device, mut volume) = small();
        let root = volume.root();
        let (file, data) = file_in(&mut volume, root, "f.bin", 4 * CS - 100, 31);
        volume.nodes[file.0].size = CS as u64 + 10;
        volume.write_entry(file).unwrap();
        volume.flush().unwrap();
        let volume = reopen(&device, volume);
        (device, volume, data)
    }

    #[test]
    fn a_chain_longer_than_the_size_is_left_alone_by_the_answers_that_are_safe() {
        let (_, mut volume, _) = longer_than_its_size();
        assert_eq!(volume.check(false, |_| {}).unwrap().warnings(), 1);
        let done = volume.repair(safe, |_| {}).unwrap();
        assert_eq!((done.fixed, done.freed_clusters), (0, 0));
        assert_eq!(done.after.warnings(), 1);
    }

    #[test]
    fn the_extra_clusters_can_be_released() {
        let (_, mut volume, data) = longer_than_its_size();
        let free = volume.free_bytes();
        let done = volume.repair(only(&[ProposalKind::TrimChain]), |_| {}).unwrap();
        assert_eq!((done.fixed, done.freed_clusters), (1, 2));
        assert!(done.after.is_clean(), "{}", messages(&done.after));
        assert_eq!(volume.free_bytes(), free + 2 * CS as u64);
        assert_same(&read_at_path(&mut volume, "f.bin"), &data[..CS + 10], "f.bin");
    }

    #[test]
    fn or_the_file_can_be_made_to_cover_them() {
        let (_, mut volume, data) = longer_than_its_size();
        let done = volume.repair(only(&[ProposalKind::GrowFile]), |_| {}).unwrap();
        assert_eq!(done.fixed, 1);
        assert!(done.after.is_clean(), "{}", messages(&done.after));
        let id = volume.resolve("f.bin").unwrap();
        assert_eq!(volume.info(id).size, 4 * CS as u64);
        assert_same(&read_all(&mut volume, id)[..data.len()], &data, "f.bin");
    }

    #[test]
    fn a_file_with_no_size_and_a_chain_can_have_the_whole_chain_released() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (file, _) = file_in(&mut volume, root, "f.bin", 2 * CS, 41);
        volume.nodes[file.0].size = 0;
        volume.write_entry(file).unwrap();
        volume.flush().unwrap();
        let mut volume = reopen(&device, volume);
        let free = volume.free_bytes();

        let done = volume.repair(only(&[ProposalKind::TrimChain]), |_| {}).unwrap();
        assert_eq!((done.fixed, done.freed_clusters), (1, 2));
        assert!(done.after.is_clean(), "{}", messages(&done.after));
        let id = volume.resolve("f.bin").unwrap();
        assert_eq!((volume.info(id).size, first_of(&volume, id)), (0, 0));
        assert_eq!(volume.free_bytes(), free + 2 * CS as u64);
    }

    #[test]
    fn a_full_folder_for_found_files_takes_what_fits_and_says_so_about_the_rest() {
        let (device, mut volume) = small();
        let root = volume.root();
        let folder = volume.create_directory(root, LOST_FOUND).unwrap();
        // the console stops at 4096 entries in a folder, and two places are left
        for i in 0..4094 {
            volume.create_file(folder, &format!("x{i}")).unwrap();
        }
        let mut lost = Vec::new();
        for i in 0..4 {
            lost.push(file_in(&mut volume, root, &format!("l{i}"), 100, 50 + i).0);
        }
        for id in lost {
            forget(&device, &mut volume, id);
        }
        let mut volume = reopen(&device, volume);

        let done = volume.repair(safe, |_| {}).unwrap();
        assert_eq!((done.moved_files, done.moved_clusters), (2, 2));
        assert!(
            done.notes
                .iter()
                .any(|n| n.contains("2 of the 4 leaked chains didn't fit")),
            "{:?}",
            done.notes
        );
        // the two that didn't fit are still there, and it's still only a warning
        assert_eq!(done.after.errors(), 0, "{}", messages(&done.after));
        assert!(messages(&done.after).contains("2 clusters are marked used but belong to nothing"));
    }

    #[test]
    fn when_every_name_for_the_folder_is_taken_it_is_said_and_nothing_is_moved() {
        let (device, mut volume) = small();
        let root = volume.root();
        volume.create_file(root, LOST_FOUND).unwrap();
        for n in 2..=10 {
            volume.create_file(root, &format!("{LOST_FOUND}{n}")).unwrap();
        }
        let (lost, _) = file_in(&mut volume, root, "lost.bin", 100, 60);
        forget(&device, &mut volume, lost);
        let mut volume = reopen(&device, volume);

        let mut asked = Vec::new();
        let done = volume
            .repair(
                |p| {
                    asked.push(p.kind);
                    p.kind == ProposalKind::MoveLeakedChains
                },
                |_| {},
            )
            .unwrap();
        assert_eq!(done.moved_files, 0);
        assert!(
            done.notes.iter().any(|n| n.contains("couldn't make the folder")),
            "{:?}",
            done.notes
        );
        // moving it didn't work, so releasing is what is offered next, and turned down
        assert_eq!(asked, [ProposalKind::MoveLeakedChains, ProposalKind::FreeLeakedChains]);
        assert_eq!(done.freed_clusters, 0);
    }

    #[test]
    fn after_turning_the_copy_down_the_chain_can_be_cut_in_the_middle() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (a, a_data) = file_in(&mut volume, root, "a.bin", 4 * CS, 23);
        let (b, _) = file_in(&mut volume, root, "b.bin", 2 * CS, 24);
        let a_chain = chain_of(&mut volume, a);
        let b_chain = chain_of(&mut volume, b);
        volume.set_fat(b_chain[0], a_chain[2]).unwrap();
        volume.flush().unwrap();
        let mut volume = reopen(&device, volume);

        let mut asked = Vec::new();
        volume
            .repair(
                |p| {
                    asked.push((p.kind, p.safe, p.alternative));
                    p.kind == ProposalKind::CutChain
                },
                |_| {},
            )
            .unwrap();
        assert_eq!(
            &asked[..2],
            [
                (ProposalKind::CopySharedClusters, true, false),
                (ProposalKind::CutChain, false, true)
            ]
        );
        // b.bin stops where it was about to run into a.bin, which is as it was
        let b = volume.resolve("b.bin").unwrap();
        assert_eq!(chain_of(&mut volume, b), [b_chain[0]]);
        assert_same(&read_at_path(&mut volume, "a.bin"), &a_data, "a.bin");
    }

    #[test]
    fn every_kind_of_problem_can_be_turned_down_and_stays_as_it_was_while_others_are_fixed() {
        let (device, mut volume) = small();
        let root = volume.root();
        let folder = volume.create_directory(root, "d").unwrap();
        let (empty, _) = file_in(&mut volume, root, "empty.bin", CS, 71);
        let (tall, _) = file_in(&mut volume, root, "tall.bin", CS, 72);
        let (looped, looped_data) = file_in(&mut volume, root, "looped.bin", 3 * CS, 73);
        let looped_chain = chain_of(&mut volume, looped);
        point_at(&mut volume, folder, 0);
        point_at(&mut volume, empty, 0);
        volume.nodes[tall.0].size = 9 * CS as u64;
        volume.write_entry(tall).unwrap();
        volume.set_fat(looped_chain[2], looped_chain[0]).unwrap();
        volume.flush().unwrap();
        let mut volume = reopen(&device, volume);
        let before = messages(&volume.check(false, |_| {}).unwrap());

        // the loop is cut, the other three are turned down, and they are asked about once
        let mut asked = Vec::new();
        let done = volume
            .repair(
                |p| {
                    asked.push(p.kind);
                    p.kind == ProposalKind::CutChain
                },
                |_| {},
            )
            .unwrap();
        assert_eq!((done.fixed, done.declined), (1, 3));
        for kind in [
            ProposalKind::RemoveEntry,
            ProposalKind::EmptyFile,
            ProposalKind::FixSize,
        ] {
            assert_eq!(asked.iter().filter(|k| **k == kind).count(), 1, "{kind:?} in {asked:?}");
        }
        let after = messages(&done.after);
        assert_ne!(before, after);
        assert!(after.contains("directory has no cluster"), "{after}");
        assert!(after.contains("has 4096 bytes but no clusters"), "{after}");
        assert!(after.contains("size needs 9 clusters but the chain has 1"), "{after}");
        assert!(!after.contains("loops back"), "{after}");
        assert_same(&read_at_path(&mut volume, "looped.bin"), &looped_data, "looped.bin");
    }

    // ---- damage made at random ----

    #[test]
    fn damage_to_one_file_doesnt_hurt_the_others() {
        for seed in 0..80u64 {
            let (device, mut volume) = small();
            let mut rng = Rng::new(seed);
            let root = volume.root();
            let mut files: Vec<(String, Vec<u8>)> = Vec::new();
            for d in 0..3 {
                let dir = volume.create_directory(root, &format!("d{d}")).unwrap();
                for i in 0..3 {
                    let size = rng.range(1, 5 * CS);
                    let (_, data) = file_in(&mut volume, dir, &format!("f{i}"), size, seed * 100 + d * 10 + i);
                    files.push((format!("d{d}\\f{i}"), data));
                }
            }
            for i in 0..3 {
                let size = rng.range(1, 5 * CS);
                let (_, data) = file_in(&mut volume, root, &format!("r{i}"), size, seed * 100 + 50 + i);
                files.push((format!("r{i}"), data));
            }
            volume.flush().unwrap();

            let victim = rng.below(files.len());
            let mut other = rng.below(files.len());
            if other == victim {
                other = (victim + 1) % files.len();
            }
            let v = volume.resolve(&files[victim].0).unwrap();
            let o = volume.resolve(&files[other].0).unwrap();
            let clusters = chain_of(&mut volume, v);
            let kind = rng.below(7);
            match kind {
                0 => volume.set_fat(clusters[rng.below(clusters.len())], 0).unwrap(),
                1 => {
                    let back = clusters[rng.below(clusters.len())];
                    volume.set_fat(*clusters.last().unwrap(), back).unwrap();
                }
                2 => {
                    let target = first_of(&volume, o);
                    point_at(&mut volume, v, target);
                }
                3 => {
                    let outside = volume.geometry.cluster_count + 1 + rng.below(50) as u32;
                    volume.set_fat(clusters[rng.below(clusters.len())], outside).unwrap();
                }
                4 => {
                    volume.nodes[v.0].size += rng.range(1, 6 * CS) as u64;
                    volume.write_entry(v).unwrap();
                }
                5 => {
                    point_at(&mut volume, v, 0);
                }
                _ => forget(&device, &mut volume, v),
            }
            volume.flush().unwrap();
            let mut volume = reopen(&device, volume);

            let done = volume.repair(safe, |_| {}).unwrap();
            assert_eq!(
                done.after.errors(),
                0,
                "seed {seed}, damage {kind} to {}: {}",
                files[victim].0,
                messages(&done.after)
            );
            for (i, (path, data)) in files.iter().enumerate() {
                if i == victim {
                    continue;
                }
                assert!(
                    read_at_path(&mut volume, path) == *data,
                    "seed {seed}, damage {kind} to {}: {path} changed",
                    files[victim].0
                );
            }
            // and a second repair has nothing left to say
            let again = volume
                .repair(
                    |p| {
                        assert!(!p.safe || p.alternative, "seed {seed}: something safe is left: {p:?}");
                        false
                    },
                    |_| {},
                )
                .unwrap();
            assert_eq!(again.fixed, 0, "seed {seed}");
        }
    }

    // ---- folders that can't be read ----

    /// Gives an entry a name length no entry can have, which is what makes its folder unreadable.
    fn spoil_name_length(device: &Arc<MemoryDevice>, vol: &mut FatxVolume, id: NodeId) {
        vol.flush().unwrap();
        let parent = vol.nodes[id.0].parent.unwrap();
        let at = vol.slot_offset(parent, vol.nodes[id.0].slot);
        device.write_at(at, &[0x90]).unwrap();
    }

    /// Writes other bytes over a cluster, as some other file's data would, and so that the first
    /// entry in it is one no entry can be.
    fn scribble_over_cluster(device: &Arc<MemoryDevice>, vol: &mut FatxVolume, cluster: u32, seed: u64) {
        vol.flush().unwrap();
        let mut bytes = random_bytes(CS, seed);
        bytes[0] = 0x90;
        device.write_at(vol.geometry.cluster_offset(cluster), &bytes).unwrap();
    }

    /// The same over the first cluster of a folder.
    fn scribble_over_folder(device: &Arc<MemoryDevice>, vol: &mut FatxVolume, folder: NodeId, seed: u64) {
        let first = first_of(vol, folder);
        scribble_over_cluster(device, vol, first, seed);
    }

    /// Whether some file in the rescue folder starts with this data.
    fn rescued_starting_with(vol: &mut FatxVolume, data: &[u8]) -> bool {
        let folder = vol.resolve("\\lost_found").unwrap();
        for child in vol.children(folder).unwrap() {
            if child.name.starts_with("FILE") {
                let bytes = read_all(vol, child.id);
                if bytes.len() >= data.len() && bytes[..data.len()] == *data {
                    return true;
                }
            }
        }
        false
    }

    #[test]
    fn entries_with_an_impossible_name_length_are_marked_deleted() {
        let (device, mut vol) = small();
        let root = vol.root();
        let games = vol.create_directory(root, "Games").unwrap();
        let (_a, a_data) = file_in(&mut vol, games, "a.bin", 9000, 1);
        let (b, b_data) = file_in(&mut vol, games, "b.bin", 5000, 2);
        let (_c, c_data) = file_in(&mut vol, games, "c.bin", 100, 3);
        spoil_name_length(&device, &mut vol, b);

        let before = vol.check(false, |_| {}).unwrap();
        assert!(
            messages(&before).contains("can't read the directory"),
            "{}",
            messages(&before)
        );

        // only the answer that loses nothing is needed, and the folder isn't taken out
        let mut asked = Vec::new();
        let done = vol
            .repair(
                |p| {
                    asked.push(p.kind);
                    p.safe
                },
                |_| {},
            )
            .unwrap();
        assert!(asked.contains(&ProposalKind::MarkBadEntries));
        assert!(!asked.contains(&ProposalKind::TakeOutFolder));
        assert_eq!(done.after.errors(), 0, "{}", messages(&done.after));
        assert!(done.taken_out.is_empty());
        assert_same(&read_at_path(&mut vol, "\\Games\\a.bin"), &a_data, "a");
        assert_same(&read_at_path(&mut vol, "\\Games\\c.bin"), &c_data, "c");
        assert!(vol.resolve("\\Games\\b.bin").is_err());
        // what the entry pointed at wasn't lost, it is a file in the rescue folder
        assert!(rescued_starting_with(&mut vol, &b_data));
        assert_nothing_left(&mut vol);
    }

    #[test]
    fn a_folder_full_of_garbage_is_taken_out_and_what_it_held_is_kept() {
        let (device, mut vol) = small();
        let root = vol.root();
        let saves = vol.create_directory(root, "Saves").unwrap();
        let inner = vol.create_directory(saves, "Inner").unwrap();
        let (_x, x_data) = file_in(&mut vol, saves, "x.bin", 6000, 5);
        let (_y, y_data) = file_in(&mut vol, inner, "y.bin", 3000, 6);
        let (_keep, keep_data) = file_in(&mut vol, root, "keep.bin", 4000, 7);
        scribble_over_folder(&device, &mut vol, saves, 9);

        let mut asked = Vec::new();
        let mut decide = |p: &Proposal| {
            asked.push(p.kind);
            matches!(p.kind, ProposalKind::TakeOutFolder | ProposalKind::MoveLeakedChains)
        };
        let done = vol.repair(&mut decide, |_| {}).unwrap();
        // the answer that loses nothing comes first, and was turned down
        assert_eq!(asked[0], ProposalKind::MarkBadEntries);
        assert_eq!(asked[1], ProposalKind::TakeOutFolder);
        assert_eq!(done.taken_out.len(), 1);
        assert_eq!(done.taken_out[0].path, "\\Saves");
        assert_eq!(done.after.errors(), 0, "{}", messages(&done.after));
        assert!(vol.resolve("\\Saves").is_err());
        assert_same(&read_at_path(&mut vol, "\\keep.bin"), &keep_data, "keep");

        // everything it held is a file in the rescue folder, the subfolder and what was in it too
        assert!(rescued_starting_with(&mut vol, &x_data));
        assert!(rescued_starting_with(&mut vol, &y_data));
        assert!(done.rescued.len() >= 4, "{:?}", done.rescued);

        // and a note says which folder it was, and which file holds its entries
        let note = String::from_utf8(read_at_path(&mut vol, "\\lost_found\\README.txt")).unwrap();
        assert!(note.contains("\\Saves"), "{note}");
        let first = done.taken_out[0].first_cluster;
        let file = done.rescued.iter().find(|r| r.first_cluster == first).unwrap();
        assert!(note.contains(&file.name), "{note}");
        assert_eq!(done.note.as_deref(), Some("\\lost_found\\README.txt"));
        assert_nothing_left(&mut vol);
    }

    #[test]
    fn the_note_of_an_earlier_repair_is_added_to_and_not_replaced() {
        let (device, mut vol) = small();
        let root = vol.root();
        for (name, seed) in [("One", 1u64), ("Two", 2)] {
            let folder = vol.create_directory(root, name).unwrap();
            file_in(&mut vol, folder, "f.bin", 3000, seed);
            scribble_over_folder(&device, &mut vol, folder, seed);
            let done = vol
                .repair(
                    only(&[ProposalKind::TakeOutFolder, ProposalKind::MoveLeakedChains]),
                    |_| {},
                )
                .unwrap();
            assert_eq!(done.taken_out.len(), 1, "{name}");
        }
        let note = String::from_utf8(read_at_path(&mut vol, "\\lost_found\\README.txt")).unwrap();
        assert!(note.contains("\\One") && note.contains("\\Two"), "{note}");
        assert_nothing_left(&mut vol);
    }

    #[test]
    fn the_root_is_never_taken_out() {
        let (device, mut vol) = small();
        let root = vol.root();
        let (_a, a_data) = file_in(&mut vol, root, "a.bin", 3000, 1);
        let (b, _) = file_in(&mut vol, root, "b.bin", 3000, 2);
        spoil_name_length(&device, &mut vol, b);
        assert!(vol.check(false, |_| {}).unwrap().errors() > 0);

        // turned down, it is left as it is, and taking the root out isn't even offered
        let done = vol
            .repair(
                |p| {
                    assert_ne!(p.kind, ProposalKind::TakeOutFolder);
                    false
                },
                |_| {},
            )
            .unwrap();
        assert_eq!(done.declined, 1);
        assert!(done.taken_out.is_empty());
        assert!(done.after.errors() > 0);

        let done = vol.repair(safe, |_| {}).unwrap();
        assert_eq!(done.after.errors(), 0, "{}", messages(&done.after));
        assert_same(&read_at_path(&mut vol, "\\a.bin"), &a_data, "a");
    }

    #[test]
    fn a_folder_with_more_entries_than_a_console_reads_is_ended_after_them() {
        use crate::fatx::volume::MAX_ENTRIES_PER_DIRECTORY;
        let (device, mut vol) = small();
        let root = vol.root();
        let big = vol.create_directory(root, "Big").unwrap();
        for n in 0..MAX_ENTRIES_PER_DIRECTORY {
            vol.create_file(big, &format!("f{n}")).unwrap();
        }
        vol.flush().unwrap();
        // one more cluster at the end of the folder, with a perfectly good entry in it
        let clusters = chain_of(&mut vol, big);
        assert_eq!(clusters.len() * vol.entries_per_cluster, MAX_ENTRIES_PER_DIRECTORY);
        let spare = vol.geometry.cluster_count - 3;
        assert_eq!(vol.fat.get(spare).unwrap(), 0);
        let eoc = vol.geometry.end_of_chain();
        vol.set_fat(*clusters.last().unwrap(), spare).unwrap();
        vol.set_fat(spare, eoc).unwrap();
        vol.fat.flush().unwrap();
        let mut entry = [0u8; 64];
        entry[0] = 1;
        entry[2] = b'z';
        device.write_at(vol.geometry.cluster_offset(spare), &entry).unwrap();

        let before = vol.check(false, |_| {}).unwrap();
        assert!(messages(&before).contains("more than 4096"), "{}", messages(&before));

        // ending it drops the entries after the first 4096, so it isn't done on its own
        let done = vol.repair(safe, |_| {}).unwrap();
        assert_eq!(done.declined, 1);
        assert!(done.after.errors() > 0);
        let done = vol.repair(only(&[ProposalKind::EndFolderEarly]), |_| {}).unwrap();
        assert_eq!(done.after.errors(), 0, "{}", messages(&done.after));
        let big = vol.resolve("\\Big").unwrap();
        assert_eq!(vol.children(big).unwrap().len(), MAX_ENTRIES_PER_DIRECTORY);
        assert_nothing_left(&mut vol);
    }

    // ---- damage made at random ----

    /// A volume with folders and files of every kind of size, and what each file holds.
    struct World {
        folders: Vec<String>,
        files: Vec<(String, Vec<u8>)>,
    }

    fn join(parent: &str, name: &str) -> String {
        if parent == "\\" {
            format!("\\{name}")
        } else {
            format!("{parent}\\{name}")
        }
    }

    fn random_world(vol: &mut FatxVolume, rng: &mut Rng) -> World {
        let mut folders: Vec<(String, NodeId)> = vec![("\\".to_string(), vol.root())];
        for n in 0..rng.range(2, 6) {
            let (parent_path, parent) = folders[rng.below(folders.len())].clone();
            let name = format!("D{n}");
            let id = vol.create_directory(parent, &name).unwrap();
            folders.push((join(&parent_path, &name), id));
        }
        let mut files = Vec::new();
        for n in 0..rng.range(6, 22) {
            let (path, folder) = folders[rng.below(folders.len())].clone();
            let size = [0usize, 1, 700, 4096, 4097, 9000, 20_000, 40_000][rng.below(8)];
            let (_, data) = file_in(vol, folder, &format!("f{n}.bin"), size, rng.next_u64());
            files.push((join(&path, &format!("f{n}.bin")), data));
        }
        vol.flush().unwrap();
        World {
            folders: folders.into_iter().skip(1).map(|(path, _)| path).collect(),
            files,
        }
    }

    /// What the volume looked like before any harm, so that the harm doesn't have to read a
    /// volume it has already damaged: where everything is and who owns each cluster.
    struct Before {
        ids: std::collections::HashMap<String, NodeId>,
        chains: std::collections::HashMap<String, Vec<u32>>,
        owners: std::collections::HashMap<u32, String>,
    }

    fn look(vol: &mut FatxVolume, world: &World) -> Before {
        let mut before = Before {
            ids: Default::default(),
            chains: Default::default(),
            owners: Default::default(),
        };
        for path in world.folders.iter().chain(world.files.iter().map(|(path, _)| path)) {
            let id = vol.resolve(path).unwrap();
            before.ids.insert(path.clone(), id);
            if first_of(vol, id) != 0 {
                let chain = chain_of(vol, id);
                for cluster in &chain {
                    before.owners.insert(*cluster, path.clone());
                }
                before.chains.insert(path.clone(), chain);
            }
        }
        before
    }

    /// Does one kind of harm at random. Says in `lost` which files might be lost to it, and
    /// leaves every other file alone.
    fn harm(
        device: &Arc<MemoryDevice>,
        vol: &mut FatxVolume,
        world: &World,
        before: &Before,
        rng: &mut Rng,
        lost: &mut std::collections::HashSet<String>,
    ) {
        use std::collections::HashSet;
        let under = |folder: &str, lost: &mut HashSet<String>| {
            let prefix = format!("{folder}\\");
            for (path, _) in &world.files {
                if path.starts_with(&prefix) {
                    lost.insert(path.clone());
                }
            }
        };
        // what the owner of a cluster that something now points at stands to lose
        let involve = |owner: &String, lost: &mut HashSet<String>| {
            lost.insert(owner.clone());
            under(owner, lost);
        };
        let mut owned: Vec<u32> = before.owners.keys().copied().collect();
        owned.sort_unstable();
        let (path, _) = world.files[rng.below(world.files.len())].clone();
        let id = before.ids[&path];
        match rng.below(7) {
            0 => {
                // a link in the chain goes to a free cluster, a bad one, somebody else's, or back
                let Some(chain) = before.chains.get(&path) else {
                    return;
                };
                let at = chain[rng.below(chain.len())];
                let target = match rng.below(4) {
                    0 => 0,
                    1 => vol.geometry.bad_cluster(),
                    2 => owned[rng.below(owned.len())],
                    _ => chain[rng.below(chain.len())],
                };
                lost.insert(path.clone());
                if let Some(owner) = before.owners.get(&target) {
                    involve(owner, lost);
                }
                vol.set_fat(at, target).unwrap();
                vol.fat.flush().unwrap();
            }
            1 => {
                lost.insert(path.clone());
                vol.nodes[id.0].size = rng.below(80_000) as u64;
                vol.write_entry(id).unwrap();
            }
            2 => {
                lost.insert(path.clone());
                let target = match rng.below(3) {
                    0 => 0,
                    1 => vol.geometry.cluster_count + 3,
                    _ => owned[rng.below(owned.len())],
                };
                if let Some(owner) = before.owners.get(&target) {
                    involve(owner, lost);
                }
                point_at(vol, id, target);
            }
            3 => {
                // an entry, of a file or of a folder, gets a name length nothing can have
                let mut all: Vec<&String> = world.folders.iter().collect();
                all.extend(world.files.iter().map(|(path, _)| path));
                let victim = all[rng.below(all.len())].clone();
                involve(&victim, lost);
                spoil_name_length(device, vol, before.ids[&victim]);
            }
            4..=6 => {
                if world.folders.is_empty() {
                    return;
                }
                let folder = world.folders[rng.below(world.folders.len())].clone();
                under(&folder, lost);
                let folder_id = before.ids[&folder];
                match rng.below(3) {
                    // as if some other file's data had been written over it
                    0 => scribble_over_cluster(device, vol, before.chains[&folder][0], rng.next_u64()),
                    // as if it had never been given a cluster
                    1 => point_at(vol, folder_id, 0),
                    // as if it had been sent to the middle of something else
                    _ => {
                        let target = owned[rng.below(owned.len())];
                        if let Some(owner) = before.owners.get(&target) {
                            involve(owner, lost);
                        }
                        point_at(vol, folder_id, target);
                    }
                }
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn random_damage_is_put_right_and_the_files_it_didnt_touch_are_kept() {
        // `FX_REPAIR_SEEDS=20000 cargo test random_damage` looks at many more volumes
        let seeds = std::env::var("FX_REPAIR_SEEDS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(120u64);
        let mut rounds_that_did_something = 0;
        for seed in 0..seeds {
            let mut rng = Rng::new(seed + 5000);
            let (device, mut vol) = small();
            let world = random_world(&mut vol, &mut rng);
            let before = look(&mut vol, &world);
            let mut lost = std::collections::HashSet::new();
            let harms = rng.range(1, 5);
            for _ in 0..harms {
                harm(&device, &mut vol, &world, &before, &mut rng, &mut lost);
            }
            vol.flush().unwrap();

            // everything is said yes to except throwing data away
            let done = vol
                .repair(|p| p.kind != ProposalKind::FreeLeakedChains, |_| {})
                .unwrap_or_else(|e| panic!("seed {seed}: the repair failed: {e}"));
            if done.fixed > 0 {
                rounds_that_did_something += 1;
            }
            assert_eq!(done.after.errors(), 0, "seed {seed}:\n{}", messages(&done.after));

            // a second repair has nothing left to ask about
            let again = vol
                .repair(|p| panic!("seed {seed}: asked again: {p:?}"), |_| {})
                .unwrap();
            assert_eq!(again.after.errors(), 0, "seed {seed}:\n{}", messages(&again.after));

            // what the harm didn't reach is as it was
            for (path, data) in &world.files {
                if lost.contains(path) {
                    continue;
                }
                let id = vol
                    .resolve(path)
                    .unwrap_or_else(|e| panic!("seed {seed}: {path} is gone ({e}), harm to {lost:?}"));
                assert_same(&read_all(&mut vol, id), data, &format!("seed {seed}: {path}"));
            }
        }
        assert!(
            rounds_that_did_something * 2 > seeds,
            "{rounds_that_did_something} of {seeds}"
        );
    }
}

/// Finding what was deleted. The files are deleted by the library, which leaves what the console
/// leaves: the entry with its first byte changed, and the clusters free. Where a test needs
/// a cluster to have been taken by something else, that is made by hand so that it doesn't
/// depend on where the volume happens to put things.
mod undeleting {
    use super::*;
    use chrono::{NaiveDate, NaiveDateTime};

    const CS: usize = 4096;

    fn small() -> (Arc<MemoryDevice>, FatxVolume) {
        create(8 << 20, 8, Flavor::Xbox360)
    }

    fn put(vol: &mut FatxVolume, parent: NodeId, name: &str, size: usize, seed: u64) -> (NodeId, Vec<u8>) {
        let id = vol.create_file(parent, name).unwrap();
        let data = random_bytes(size, seed);
        vol.write(id, 0, &data).unwrap();
        (id, data)
    }

    fn chain_of(vol: &mut FatxVolume, id: NodeId) -> Vec<u32> {
        let first = vol.nodes[id.0].first_cluster;
        let mut out = Vec::new();
        if first == 0 {
            return out;
        }
        let mut c = first;
        loop {
            out.push(c);
            let next = vol.fat.get(c).unwrap();
            if next >= vol.geometry.end_threshold() {
                return out;
            }
            c = next;
            assert!(out.len() < 100_000, "a chain that doesn't end");
        }
    }

    fn date(year: i32, month: u32, day: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(year, month, day)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap()
    }

    fn modified_on(vol: &mut FatxVolume, id: NodeId, when: NaiveDateTime) {
        vol.nodes[id.0].modified = crate::fatx::time::encode(when, Flavor::Xbox360);
        vol.write_entry(id).unwrap();
    }

    /// Where the entry of a file or folder starts on the device.
    fn entry_at(vol: &FatxVolume, id: NodeId) -> u64 {
        let parent = vol.nodes[id.0].parent.unwrap();
        vol.slot_offset(parent, vol.nodes[id.0].slot)
    }

    /// Makes a file that is there own `cluster`, which was free. It goes in `parent`, which has to be
    /// another folder than the one the deleted entry is in, or it would take the place of that entry.
    fn live_file_owning(vol: &mut FatxVolume, parent: NodeId, name: &str, cluster: u32) -> NodeId {
        // nothing is written to any cluster, so what a deleted file left in them stays
        let id = vol.create_file(parent, name).unwrap();
        let end = vol.geometry.end_of_chain();
        vol.set_fat(cluster, end).unwrap();
        vol.nodes[id.0].first_cluster = cluster;
        vol.nodes[id.0].size = 100;
        vol.nodes[id.0].map = None;
        vol.write_entry(id).unwrap();
        id
    }

    fn found_after_reopening(device: &Arc<MemoryDevice>, mut vol: FatxVolume) -> (FatxVolume, Deleted) {
        vol.flush().unwrap();
        let mut vol = reopen(device, vol);
        let found = vol.find_deleted(FindOptions::default()).unwrap();
        (vol, found)
    }

    fn entry<'a>(found: &'a Deleted, path: &str) -> &'a DeletedEntry {
        found.entries.iter().find(|e| e.path == path).unwrap_or_else(|| {
            panic!(
                "{path} isn't in {:?}",
                found.entries.iter().map(|e| &e.path).collect::<Vec<_>>()
            )
        })
    }

    fn contents(vol: &FatxVolume, entry: &DeletedEntry) -> Vec<u8> {
        let mut out = Vec::new();
        vol.read_deleted(entry, &mut out).unwrap();
        out
    }

    fn assert_same(got: &[u8], want: &[u8], what: &str) {
        if got != want {
            let first = got.iter().zip(want).position(|(a, b)| a != b);
            panic!(
                "{what}: {} bytes against {} bytes, the first difference is at {first:?}",
                got.len(),
                want.len()
            );
        }
    }

    // ---- what is found, and how sure it is ----

    #[test]
    fn a_deleted_file_nothing_touched_is_intact_and_reads_back_as_it_was() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (_, kept) = put(&mut volume, root, "keep.bin", 2 * CS, 1);
        let (gone, data) = put(&mut volume, root, "gone.bin", 3 * CS + 100, 2);
        let chain = chain_of(&mut volume, gone);
        modified_on(&mut volume, gone, date(2026, 3, 4));
        volume.delete(gone).unwrap();

        let (mut volume, found) = found_after_reopening(&device, volume);
        assert_eq!(found.entries.len(), 1, "{:?}", found.entries);
        let e = entry(&found, "\\gone.bin");
        assert_eq!(e.chances, Recoverability::Intact);
        assert_eq!(e.why, "");
        assert_eq!(
            (e.name.as_str(), e.size, e.is_folder),
            ("gone.bin", data.len() as u64, false)
        );
        assert_eq!(e.first_cluster, chain[0]);
        assert_eq!(e.clusters, chain);
        assert_eq!(e.modified, date(2026, 3, 4));
        assert!(!e.in_deleted_folder);
        assert_same(&contents(&volume, e), &data, "gone.bin");
        // and the file that wasn't deleted is fine
        let id = volume.resolve("keep.bin").unwrap();
        assert_same(&read_all(&mut volume, id), &kept, "keep.bin");
    }

    #[test]
    fn several_deleted_files_each_get_their_own_clusters() {
        let (device, mut volume) = small();
        let root = volume.root();
        let mut gone = Vec::new();
        for (i, size) in [100, 5 * CS, CS, 2 * CS + 1].into_iter().enumerate() {
            let (id, data) = put(&mut volume, root, &format!("f{i}.bin"), size, 10 + i as u64);
            gone.push((id, data));
        }
        // the first, the third and the last
        for &i in &[0usize, 2, 3] {
            volume.delete(gone[i].0).unwrap();
        }
        let (volume, found) = found_after_reopening(&device, volume);
        assert_eq!(found.entries.len(), 3);
        for &i in &[0usize, 2, 3] {
            let e = entry(&found, &format!("\\f{i}.bin"));
            assert_eq!(e.chances, Recoverability::Intact, "f{i}");
            assert_same(&contents(&volume, e), &gone[i].1, &format!("f{i}"));
        }
    }

    #[test]
    fn a_deleted_file_with_nothing_in_it_is_intact_and_has_nothing_to_read() {
        let (device, mut volume) = small();
        let root = volume.root();
        let empty = volume.create_file(root, "empty.txt").unwrap();
        volume.delete(empty).unwrap();
        let (volume, found) = found_after_reopening(&device, volume);
        let e = entry(&found, "\\empty.txt");
        assert_eq!((e.chances, e.size, e.clusters.len()), (Recoverability::Intact, 0, 0));
        assert!(contents(&volume, e).is_empty());
    }

    #[test]
    fn a_file_whose_first_cluster_was_taken_by_a_new_one_is_lost() {
        let (device, mut volume) = small();
        let root = volume.root();
        // the new file is in another folder, because it would take the entry of the deleted one
        let other = volume.create_directory(root, "other").unwrap();
        let (old, _) = put(&mut volume, root, "old.bin", 3 * CS, 3);
        let old_chain = chain_of(&mut volume, old);
        // no room but what the old one has, so what is made next has to be put there
        let room = volume.free_bytes() as usize;
        put(&mut volume, root, "filler.bin", room, 4);
        volume.delete(old).unwrap();
        let (new, _) = put(&mut volume, other, "new.bin", 2 * CS, 5);
        let new_chain = chain_of(&mut volume, new);
        assert_eq!(
            new_chain,
            old_chain[..2],
            "the new file wasn't put where the old one was"
        );

        let (_, found) = found_after_reopening(&device, volume);
        let e = entry(&found, "\\old.bin");
        assert_eq!(e.chances, Recoverability::Lost);
        assert!(e.why.contains("first cluster is in use"), "{}", e.why);
        assert!(e.clusters.is_empty());
        // the new file is there, it isn't something that was deleted
        assert!(found.entries.iter().all(|e| e.name != "new.bin"));
    }

    #[test]
    fn a_cluster_in_the_way_is_skipped_and_the_file_is_called_scattered() {
        let (device, mut volume) = small();
        let root = volume.root();
        let other = volume.create_directory(root, "other").unwrap();
        let (gone, data) = put(&mut volume, root, "gone.bin", 4 * CS, 6);
        let chain = chain_of(&mut volume, gone);
        assert!(chain.windows(2).all(|w| w[1] == w[0] + 1), "{chain:?}");
        volume.delete(gone).unwrap();
        live_file_owning(&mut volume, other, "taker.bin", chain[2]);

        let (volume, found) = found_after_reopening(&device, volume);
        let e = entry(&found, "\\gone.bin");
        assert_eq!(e.chances, Recoverability::Scattered);
        assert!(e.why.contains("1 cluster in use had to be skipped"), "{}", e.why);
        // what it takes is the next free one, which isn't what was there
        assert_eq!(e.clusters, [chain[0], chain[1], chain[3], chain[3] + 1]);
        let read = contents(&volume, e);
        assert_same(
            &read[..2 * CS],
            &data[..2 * CS],
            "the part before the cluster that is gone",
        );
        assert_ne!(read[2 * CS..], data[2 * CS..], "it can't have what was written over");
    }

    #[test]
    fn a_leaked_chain_where_one_is_needed_is_taken_in_unless_that_is_turned_off() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (gone, data) = put(&mut volume, root, "gone.bin", 4 * CS, 7);
        let chain = chain_of(&mut volume, gone);
        volume.delete(gone).unwrap();
        // two of its clusters are in use again, in a chain that no file owns
        volume.set_fat(chain[2], chain[3]).unwrap();
        let end = volume.geometry.end_of_chain();
        volume.set_fat(chain[3], end).unwrap();
        volume.flush().unwrap();

        let mut volume = reopen(&device, volume);
        let with = volume.find_deleted(FindOptions::default()).unwrap();
        let e = entry(&with, "\\gone.bin");
        assert_eq!(e.chances, Recoverability::Scattered);
        assert!(e.why.contains("chain of leaked clusters"), "{}", e.why);
        assert_eq!(e.clusters, chain);
        assert_same(&contents(&volume, e), &data, "gone.bin");

        let without = volume
            .find_deleted(FindOptions {
                adopt_leaked_chains: false,
            })
            .unwrap();
        let e = entry(&without, "\\gone.bin");
        assert_eq!(e.chances, Recoverability::Scattered);
        assert_eq!(e.clusters[..2], chain[..2]);
        assert!(
            !e.clusters.contains(&chain[2]) && !e.clusters.contains(&chain[3]),
            "{:?}",
            e.clusters
        );
    }

    #[test]
    fn two_deleted_files_that_want_the_same_clusters_are_both_contested_and_both_still_read() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (a, a_data) = put(&mut volume, root, "a.bin", 4 * CS, 8);
        let (b, b_data) = put(&mut volume, root, "b.bin", 2 * CS, 9);
        let a_chain = chain_of(&mut volume, a);
        modified_on(&mut volume, a, date(2026, 1, 1));
        modified_on(&mut volume, b, date(2026, 6, 1));
        let b_entry = entry_at(&volume, b);
        volume.delete(a).unwrap();
        volume.delete(b).unwrap();
        volume.flush().unwrap();
        // b's entry says that it starts at the third cluster of a, as if it was written over the end of it
        device.write_at(b_entry + 0x2C, &a_chain[2].to_be_bytes()).unwrap();

        let mut volume = reopen(&device, volume);
        let found = volume.find_deleted(FindOptions::default()).unwrap();
        let a_found = entry(&found, "\\a.bin");
        let b_found = entry(&found, "\\b.bin");
        // neither is called intact, and neither is taken away from the other
        assert_eq!(a_found.chances, Recoverability::Contested);
        assert_eq!(b_found.chances, Recoverability::Contested);
        assert_eq!(a_found.clusters, a_chain);
        assert_eq!(b_found.clusters, [a_chain[2], a_chain[3]]);
        // and each says who it is up against, and which of them is newer
        assert!(
            a_found
                .why
                .contains("2 of its clusters are also wanted by \\b.bin (newer)"),
            "{}",
            a_found.why
        );
        assert!(
            b_found
                .why
                .contains("2 of its clusters are also wanted by \\a.bin (older)"),
            "{}",
            b_found.why
        );
        // what is read is what is in those clusters, for both
        assert_same(&contents(&volume, a_found), &a_data, "a.bin");
        assert_same(&contents(&volume, b_found)[..CS], &a_data[2 * CS..3 * CS], "b.bin");
        let _ = b_data;
    }

    #[test]
    fn a_size_that_no_free_clusters_can_hold_is_lost() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (gone, _) = put(&mut volume, root, "gone.bin", 3 * CS, 11);
        let at = entry_at(&volume, gone);
        let room = volume.free_bytes() as usize;
        put(&mut volume, root, "filler.bin", room, 12);
        volume.delete(gone).unwrap();
        volume.flush().unwrap();
        // it says it was ten clusters long, and the free ones are three
        device.write_at(at + 0x30, &((10 * CS) as u32).to_be_bytes()).unwrap();

        let mut volume = reopen(&device, volume);
        let found = volume.find_deleted(FindOptions::default()).unwrap();
        let e = entry(&found, "\\gone.bin");
        assert_eq!(e.chances, Recoverability::Lost);
        assert!(e.why.contains("aren't enough free clusters"), "{}", e.why);
    }

    // ---- folders ----

    #[test]
    fn what_was_in_a_deleted_folder_is_found_inside_it() {
        let (device, mut volume) = small();
        let root = volume.root();
        let folder = volume.create_directory(root, "saves").unwrap();
        let (x, x_data) = put(&mut volume, folder, "x.bin", CS + 10, 21);
        let (y, y_data) = put(&mut volume, folder, "y.bin", 2 * CS, 22);
        // how the folder goes: what is in it first, and then the folder
        volume.delete(x).unwrap();
        volume.delete(y).unwrap();
        volume.delete(folder).unwrap();

        let (volume, found) = found_after_reopening(&device, volume);
        let f = entry(&found, "\\saves");
        assert_eq!(
            (f.is_folder, f.chances, f.in_deleted_folder),
            (true, Recoverability::Intact, false)
        );
        for (name, data) in [("x.bin", &x_data), ("y.bin", &y_data)] {
            let e = entry(&found, &format!("\\saves\\{name}"));
            assert!(e.in_deleted_folder, "{name}");
            assert_eq!(e.chances, Recoverability::Intact, "{name}");
            assert_same(&contents(&volume, e), data, name);
        }
    }

    #[test]
    fn a_folder_that_has_been_written_over_is_lost_and_what_it_held_isnt_listed() {
        let (device, mut volume) = small();
        let root = volume.root();
        let other = volume.create_directory(root, "other").unwrap();
        let folder = volume.create_directory(root, "saves").unwrap();
        let (x, _) = put(&mut volume, folder, "x.bin", CS, 23);
        let folder_cluster = volume.nodes[folder.0].first_cluster;
        volume.delete(x).unwrap();
        volume.delete(folder).unwrap();
        live_file_owning(&mut volume, other, "taker.bin", folder_cluster);

        let (_, found) = found_after_reopening(&device, volume);
        let f = entry(&found, "\\saves");
        assert_eq!(f.chances, Recoverability::Lost);
        assert!(f.why.contains("cluster is in use again"), "{}", f.why);
        assert!(found.entries.iter().all(|e| e.name != "x.bin"), "{:?}", found.entries);
    }

    // ---- entries that are there but aren't found, or that aren't what they look like ----

    #[test]
    fn a_slot_that_was_used_again_leaves_no_trace_of_what_was_in_it() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (gone, _) = put(&mut volume, root, "gone.bin", CS, 31);
        volume.delete(gone).unwrap();
        put(&mut volume, root, "new.bin", CS, 32);
        let (_, found) = found_after_reopening(&device, volume);
        assert!(found.entries.is_empty(), "{:?}", found.entries);
    }

    #[test]
    fn what_was_moved_leaves_no_deleted_copy_and_what_was_renamed_in_place_leaves_nothing() {
        let (device, mut volume) = small();
        let root = volume.root();
        let other = volume.create_directory(root, "other").unwrap();
        let (moved, moved_data) = put(&mut volume, root, "before.bin", 2 * CS, 33);
        let (renamed, renamed_data) = put(&mut volume, root, "old name.bin", CS, 34);
        volume.rename(moved, other, "after.bin", false).unwrap();
        volume.rename(renamed, root, "new name.bin", false).unwrap();

        let (mut volume, found) = found_after_reopening(&device, volume);
        // moving a file leaves its old entry, for a file that is still there, and that isn't listed
        assert!(found.entries.is_empty(), "{:?}", found.entries);
        assert!(
            found.notes.iter().any(|n| n.contains("moved or renamed")),
            "{:?}",
            found.notes
        );
        let id = volume.resolve("other\\after.bin").unwrap();
        assert_same(&read_all(&mut volume, id), &moved_data, "after.bin");
        let id = volume.resolve("new name.bin").unwrap();
        assert_same(&read_all(&mut volume, id), &renamed_data, "new name.bin");
    }

    #[test]
    fn an_entry_after_the_end_of_a_folder_is_found_too() {
        let (device, mut volume) = small();
        let root = volume.root();
        let mut files = Vec::new();
        for i in 0..4 {
            files.push(put(&mut volume, root, &format!("f{i}.bin"), CS + i, 40 + i as u64));
        }
        let third_at = entry_at(&volume, files[2].0);
        volume.delete(files[2].0).unwrap();
        volume.delete(files[3].0).unwrap();
        volume.flush().unwrap();
        // the end of the entries is moved back to where the third was, over the length of its name
        device.write_at(third_at, &[0xFF]).unwrap();

        let mut volume = reopen(&device, volume);
        // the folder as it is now doesn't have them
        let names: Vec<String> = volume.children(root).unwrap().into_iter().map(|c| c.name).collect();
        assert!(names.iter().all(|n| n != "f2.bin" && n != "f3.bin"), "{names:?}");
        let found = volume.find_deleted(FindOptions::default()).unwrap();
        for i in [2usize, 3] {
            let e = entry(&found, &format!("\\f{i}.bin"));
            assert_eq!(e.chances, Recoverability::Intact, "f{i}");
            assert_same(&contents(&volume, e), &files[i].1, &format!("f{i}"));
        }
    }

    #[test]
    fn garbage_after_the_end_of_a_folder_isnt_taken_for_entries() {
        let (device, mut volume) = small();
        let root = volume.root();
        put(&mut volume, root, "a.bin", CS, 50);
        volume.flush().unwrap();
        // a folder's cluster that still has bits of something that was written there before
        let root_cluster = volume.nodes[root.0].first_cluster;
        let at = volume.geometry.cluster_offset(root_cluster);
        let junk = random_bytes(CS - 256, 51);
        device.write_at(at + 256, &junk).unwrap();
        let mut volume = reopen(&device, volume);
        let found = volume.find_deleted(FindOptions::default()).unwrap();
        assert!(found.entries.is_empty(), "{:?}", found.entries);
    }

    // ---- it only reads ----

    #[test]
    fn looking_for_what_was_deleted_and_reading_it_writes_nothing() {
        let (device, mut volume) = small();
        let root = volume.root();
        let (gone, data) = put(&mut volume, root, "gone.bin", 3 * CS, 60);
        put(&mut volume, root, "kept.bin", CS, 61);
        volume.delete(gone).unwrap();
        volume.close().unwrap();

        let shared: Device = device.clone();
        let recorder = Arc::new(RecordingDevice::new(shared));
        let on_record: Device = recorder.clone();
        let mut volume = FatxVolume::open(on_record, true).unwrap();
        let found = volume.find_deleted(FindOptions::default()).unwrap();
        let e = entry(&found, "\\gone.bin");
        assert_same(&contents(&volume, e), &data, "gone.bin");
        assert_eq!(recorder.lowest_write(), u64::MAX, "something was written");
    }

    #[test]
    fn what_is_lost_or_a_folder_has_nothing_to_read() {
        let (device, mut volume) = small();
        let root = volume.root();
        let folder = volume.create_directory(root, "d").unwrap();
        let (gone, _) = put(&mut volume, root, "gone.bin", CS, 62);
        volume.delete(gone).unwrap();
        volume.delete(folder).unwrap();
        let (volume, mut found) = found_after_reopening(&device, volume);
        let folder_entry = entry(&found, "\\d").clone();
        assert!(volume.read_deleted(&folder_entry, &mut Vec::new()).is_err());
        let file = found.entries.iter_mut().find(|e| e.name == "gone.bin").unwrap();
        file.chances = Recoverability::Lost;
        assert!(volume.read_deleted(file, &mut Vec::new()).is_err());
    }

    // ---- what was and what is found, over many random histories ----

    /// Files made and deleted in a random order. Where each file was, and what was in it, is known,
    /// so what is found can be held against it. These have to hold whatever the guesses are:
    ///
    /// - if any cluster a file had is in use now, it isn't called intact, and if the first one is,
    ///   it is lost;
    /// - an intact file's clusters are one after the other, free, and wanted by no other file;
    /// - a file that was in one piece, that nothing has been written over and that no other deleted
    ///   file overlaps comes back exactly as it was, and is called intact, unless the guess of
    ///   some other deleted file reaches into its clusters, in which case it is called contested
    ///   and still reads as it was.
    #[test]
    fn what_is_called_intact_never_has_anything_in_use_and_what_nothing_touched_comes_back() {
        let mut intact_and_compared = 0;
        let mut contested_and_compared = 0;
        let mut found_any = 0;
        for seed in 0..600u64 {
            let (device, mut volume) = small();
            let mut rng = Rng::new(seed);
            let root = volume.root();
            let mut alive: Vec<(String, NodeId)> = Vec::new();
            // path, what was in it and its clusters
            let mut gone: Vec<(String, Vec<u8>, Vec<u32>)> = Vec::new();
            for step in 0..40 {
                if alive.len() < 3 || rng.below(3) != 0 {
                    let name = format!("f{step}.bin");
                    let size = rng.range(1, 6 * CS);
                    let (id, _) = put(&mut volume, root, &name, size, seed * 1000 + step as u64);
                    alive.push((name, id));
                } else {
                    let (name, id) = alive.swap_remove(rng.below(alive.len()));
                    let chain = chain_of(&mut volume, id);
                    let size = volume.info(id).size as usize;
                    let mut data = vec![0u8; size];
                    let got = volume.read(id, 0, &mut data).unwrap();
                    assert_eq!(got, size);
                    volume.delete(id).unwrap();
                    gone.push((name, data, chain));
                }
            }
            volume.flush().unwrap();
            let mut volume = reopen(&device, volume);
            let found = volume.find_deleted(FindOptions::default()).unwrap();
            found_any += usize::from(!found.entries.is_empty());

            for (name, data, chain) in &gone {
                let Some(e) = found.entries.iter().find(|e| &e.name == name) else {
                    // its entry was used for something else
                    continue;
                };
                let in_use: Vec<bool> = chain.iter().map(|&c| volume.fat.get(c).unwrap() != 0).collect();
                if in_use.iter().any(|&u| u) {
                    assert_ne!(
                        e.chances,
                        Recoverability::Intact,
                        "seed {seed}: {name} has clusters in use"
                    );
                }
                if in_use[0] {
                    assert_eq!(e.chances, Recoverability::Lost, "seed {seed}: {name}");
                }
                let reached_by_another = found
                    .entries
                    .iter()
                    .any(|o| o.name != *name && o.clusters.iter().any(|c| e.clusters.contains(c)));
                if e.chances == Recoverability::Intact {
                    assert!(
                        e.clusters.windows(2).all(|w| w[1] == w[0] + 1),
                        "seed {seed}: {name}: {:?}",
                        e.clusters
                    );
                    for &c in &e.clusters {
                        assert_eq!(
                            volume.fat.get(c).unwrap(),
                            0,
                            "seed {seed}: {name}: cluster {c} isn't free"
                        );
                    }
                    assert!(!reached_by_another, "seed {seed}: {name} is intact and shares clusters");
                }
                let one_piece = chain.windows(2).all(|w| w[1] == w[0] + 1);
                let overlapped = gone
                    .iter()
                    .any(|(other, _, c)| other != name && c.iter().any(|x| chain.contains(x)));
                if one_piece && in_use.iter().all(|&u| !u) && !overlapped {
                    // it comes back as it was, and the one way it isn't called intact is that some
                    // other deleted file's guess has got into its clusters
                    assert_same(&contents(&volume, e), data, &format!("seed {seed}: {name}"));
                    if e.chances == Recoverability::Intact {
                        intact_and_compared += 1;
                    } else {
                        assert_eq!(e.chances, Recoverability::Contested, "seed {seed}: {name}: {}", e.why);
                        assert!(
                            reached_by_another,
                            "seed {seed}: {name} is contested and nobody else wants anything of it"
                        );
                        contested_and_compared += 1;
                    }
                }
            }
        }
        // most of them have a file deleted and its entry not used again
        assert!(found_any > 50, "only {found_any} of the histories had anything deleted");
        assert!(
            intact_and_compared > 100,
            "only {intact_and_compared} intact files were held against what they were"
        );
        // the other way it can go, which is what had to be given up for it: a good file called contested
        // because another one has clusters that aren't its own. It has to be rare for this to be any use.
        eprintln!("compared: {intact_and_compared} intact, {contested_and_compared} contested, {found_any} histories");
        assert!(
            contested_and_compared * 5 < intact_and_compared,
            "{contested_and_compared} contested against {intact_and_compared} intact"
        );
    }

    #[test]
    fn folders_that_lead_back_to_themselves_are_looked_at_once() {
        let (_device, mut vol) = small();
        let root = vol.root();
        let a = vol.create_directory(root, "A").unwrap();
        let b = vol.create_directory(a, "B").unwrap();
        let (_file, _) = {
            let id = vol.create_file(a, "x.bin").unwrap();
            vol.write(id, 0, &random_bytes(5000, 1)).unwrap();
            (id, ())
        };
        // the entry of B points at the cluster of A, and the one of A at the cluster of the root,
        // so that going into a folder never gets to the end of them
        let a_first = vol.nodes[a.0].first_cluster;
        let root_first = vol.nodes[root.0].first_cluster;
        vol.nodes[b.0].first_cluster = a_first;
        vol.write_entry(b).unwrap();
        vol.nodes[a.0].first_cluster = root_first;
        vol.write_entry(a).unwrap();
        vol.flush().unwrap();

        let found = vol.find_deleted(FindOptions::default()).unwrap();
        assert!(
            found
                .notes
                .iter()
                .any(|n| n.contains("same folder as one that was already looked at")),
            "{:?}",
            found.notes
        );
    }

    #[test]
    fn moving_a_folder_that_leads_back_to_itself_ends_with_an_error() {
        let (device, mut vol) = small();
        let root = vol.root();
        let a = vol.create_directory(root, "A").unwrap();
        let b = vol.create_directory(a, "B").unwrap();
        vol.create_directory(root, "Other").unwrap();
        // the entry of B points at the cluster of A, so that there is no longest path under A
        let a_first = vol.nodes[a.0].first_cluster;
        vol.nodes[b.0].first_cluster = a_first;
        vol.write_entry(b).unwrap();
        vol.flush().unwrap();
        // a volume that is read from the drive again, as it is when it is opened with the damage
        let mut vol = FatxVolume::open(device, true).unwrap();
        let a = vol.resolve("\\A").unwrap();
        let other = vol.resolve("\\Other").unwrap();
        // moving A has to know how long the longest path under it is, and it must come to an end
        assert!(vol.rename(a, other, "A", false).is_err());
    }
}
