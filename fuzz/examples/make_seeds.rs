//! Makes the files the fuzzer starts from, so that it begins with things that are nearly right
//! and not with noise: `cargo run --example make_seeds` writes them into `seeds/<target>/`.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use fx_core::device::{BlockDevice, Device, MemoryDevice};
use fx_core::fatx::{self, FatxVolume, Flavor, FormatOptions};
use fx_core::overlay::OverlayDevice;

const VOLUME_LENGTH: u64 = 512 << 10;

/// Where in the drive, and what, a changes file is made to hold.
type Writes = Vec<(u64, Vec<u8>)>;

fn write(target: &str, name: &str, bytes: &[u8]) {
    let folder = Path::new("seeds").join(target);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(name), bytes).unwrap();
}

fn content(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|n| (n as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

/// A volume with folders and files, as the bytes of the partition.
fn volume(flavor: Flavor, deleted: bool) -> Vec<u8> {
    let memory = Arc::new(MemoryDevice::new(VOLUME_LENGTH));
    let device: Device = memory.clone();
    fatx::format(
        &device,
        0,
        VOLUME_LENGTH,
        &FormatOptions {
            flavor,
            sectors_per_cluster: 8,
            volume_id: Some(0x1234_ABCD),
            label: None,
        },
        |_| {},
    )
    .unwrap();
    let mut volume = FatxVolume::open(device.clone(), true).unwrap();
    let root = volume.root();
    let saves = volume.create_directory(root, "Saves").unwrap();
    let games = volume.create_directory(root, "Games").unwrap();
    let inner = volume.create_directory(games, "Inner").unwrap();
    for (parent, name, size, seed) in [
        (root, "hello.txt", 21usize, 1u8),
        (saves, "save1.bin", 9000, 2),
        (saves, "save2.bin", 100_000, 3),
        (games, "game.bin", 40_000, 4),
        (inner, "deep.bin", 4097, 5),
    ] {
        let file = volume.create_file(parent, name).unwrap();
        volume.write(file, 0, &content(size, seed)).unwrap();
    }
    if deleted {
        for (parent, name) in [(saves, "gone1.bin"), (games, "gone2.bin")] {
            let file = volume.create_file(parent, name).unwrap();
            volume.write(file, 0, &content(30_000, 9)).unwrap();
            volume.delete(file).unwrap();
        }
    }
    volume.close().unwrap();
    let mut bytes = vec![0u8; VOLUME_LENGTH as usize];
    memory.read_at(0, &mut bytes).unwrap();
    bytes
}

/// Changes the first byte of the entry of a file, which is how it is deleted (0xE5), or spoiled.
fn patch_entry(bytes: &mut [u8], name: &str, first_byte: u8) {
    let mut needle = vec![name.len() as u8, 0x00];
    needle.extend_from_slice(name.as_bytes());
    let at = bytes
        .windows(needle.len())
        .position(|window| window == needle.as_slice())
        .expect("the entry is there");
    bytes[at] = first_byte;
}

fn main() {
    let plain = volume(Flavor::Xbox360, false);
    let with_deleted = volume(Flavor::Xbox360, true);
    let original = volume(Flavor::Xbox, false);

    let mut leaked = plain.clone();
    patch_entry(&mut leaked, "save2.bin", 0xE5);
    let mut unreadable = plain.clone();
    patch_entry(&mut unreadable, "game.bin", 0x90);
    let mut unreadable_root = plain.clone();
    patch_entry(&mut unreadable_root, "hello.txt", 0xFE);

    for (name, bytes) in [
        ("plain.bin", &plain),
        ("with_deleted.bin", &with_deleted),
        ("xbox.bin", &original),
        ("leaked_chain.bin", &leaked),
        ("unreadable_folder.bin", &unreadable),
        ("unreadable_root.bin", &unreadable_root),
    ] {
        write("volume_open", name, bytes);
    }
    for (name, bytes) in [
        ("plain.bin", &plain),
        ("xbox.bin", &original),
        ("unreadable_folder.bin", &unreadable),
    ] {
        // what the scanner is given: a first byte that says it is a single partition, then it
        let mut as_image = vec![0u8];
        as_image.extend_from_slice(bytes);
        write("partition_scan", name, &as_image);
    }
    // the same as places on a drive that is bigger than what is given
    for class in [1u8, 2, 3] {
        let mut spread = vec![class];
        for _ in 0..15 {
            spread.extend_from_slice(&plain[..4096]);
        }
        write("partition_scan", &format!("spread_{class}.bin"), &spread);
    }

    // changes files for the drive the target always uses
    let base = fx_fuzz::fxdiff_base_bytes();
    let changes: [(&str, Writes); 3] = [
        ("one_write.fxdiff", vec![(100, b"hello".to_vec())]),
        (
            "several.fxdiff",
            vec![
                (4090, content(20, 1)),
                (70_000, content(9_000, 2)),
                (base.len() as u64 - 7, content(7, 3)),
            ],
        ),
        (
            "many.fxdiff",
            (0..40u64).map(|n| (n * 20_011, content(3_000, n as u8))).collect(),
        ),
    ];
    for (name, writes) in changes {
        let path = std::env::temp_dir().join(format!("fx-seed-{name}"));
        let _ = fs::remove_file(&path);
        {
            let overlay =
                OverlayDevice::open_with_identity(fx_fuzz::memory_device(&base), &path, fx_fuzz::FXDIFF_KEY).unwrap();
            for (at, data) in writes {
                overlay.write_at(at, &data).unwrap();
            }
            overlay.flush().unwrap();
        }
        write("fxdiff_reader", name, &fs::read(&path).unwrap());
        let _ = fs::remove_file(&path);
    }

    let settings = [
        ("empty.json", "{}"),
        (
            "all.json",
            "{\n  \"dark\": true,\n  \"try_out\": false,\n  \"changes_file\": \"C:\\\\tmp\\\\changes.fxdiff\",\n  \"cut_names\": true,\n  \"mount_point\": \"/mnt/xbox\",\n  \"owner\": \"me\",\n  \"group\": \"users\",\n  \"mask\": \"022\"\n}\n",
        ),
        (
            "escapes.json",
            "{\"owner\": \"caf\\u00e9 \\\"quoted\\\" \\n tab\\t\", \"unknown\": [1, {\"a\": null}], \"dark\": false}",
        ),
        ("cut_short.json", "{\"dark\": true, \"mount_point\": \"/mnt/x"),
    ];
    for (name, text) in settings {
        write("preferences", name, text.as_bytes());
    }
    println!("seeds written to seeds/");
}
