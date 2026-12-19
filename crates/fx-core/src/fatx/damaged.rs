//! A damaged image must never make the reader panic or hang. Real drives get bad sectors,
//! get pulled out half way through a write, or turn out not to be what they were thought to
//! be, and a tool that is pointed at one has to fail with an error, not fall over.
//!
//! Each round takes a volume with some folders and files in it, ruins a few bytes in the
//! places that matter (header, FAT, directories) or anywhere at all, and then asks the reader
//! to open it, list everything, read everything, check it and write to it. The only way to fail
//! is to panic or to take too long.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use super::*;
use crate::device::{BlockDevice, Device, MemoryDevice};
use crate::testing::*;

const LENGTH: u64 = 16 << 20;

/// how many of the damaged images could still be opened, so the test can't pass by refusing them all
static OPENED: AtomicUsize = AtomicUsize::new(0);

fn healthy_image() -> Vec<u8> {
    let (device, mut volume) = create(LENGTH, 0x20, Flavor::Xbox360);
    let root = volume.root();
    let mut rng = Rng::new(1);
    for d in 0..6 {
        let dir = volume.create_directory(root, &format!("Folder{d}")).unwrap();
        for f in 0..7 {
            let file = volume.create_file(dir, &format!("file{f}.bin")).unwrap();
            let size = rng.range(1, 70_000);
            volume.write(file, 0, &random_bytes(size, (d * 10 + f) as u64)).unwrap();
        }
        let inner = volume.create_directory(dir, "inner").unwrap();
        let file = volume.create_file(inner, "deep.txt").unwrap();
        volume.write(file, 0, b"deep down").unwrap();
    }
    volume.set_label("Healthy").unwrap();
    volume.close().unwrap();
    let mut bytes = vec![0u8; LENGTH as usize];
    device.read_at(0, &mut bytes).unwrap();
    bytes
}

/// Ruins a few bytes, mostly where the structure lives.
fn damage(bytes: &mut [u8], seed: u64) {
    let mut rng = Rng::new(seed);
    let geometry = Geometry::compute(LENGTH, 0x20).unwrap();
    let structure = geometry.data_offset as usize + 8 * geometry.cluster_size as usize;
    for _ in 0..rng.range(1, 14) {
        let at = match rng.below(4) {
            0 => rng.below(0x1000),
            1 => rng.range(0x1000, geometry.data_offset as usize),
            2 => rng.range(geometry.data_offset as usize, structure),
            _ => rng.below(bytes.len()),
        };
        bytes[at] = match rng.below(4) {
            0 => 0x00,
            1 => 0xFF,
            _ => rng.below(256) as u8,
        };
    }
}

fn walk(volume: &mut FatxVolume, node: NodeId, depth: usize, seen: &mut usize) {
    if depth > 16 || *seen > 20_000 {
        return;
    }
    *seen += 1;
    let info = volume.info(node);
    if info.is_directory {
        if let Ok(children) = volume.children(node) {
            for child in children {
                walk(volume, child.id, depth + 1, seen);
            }
        }
    } else {
        let mut buffer = vec![0u8; 64 * 1024];
        let _ = volume.read(node, 0, &mut buffer);
        let _ = volume.read(node, info.size.saturating_sub(10), &mut buffer);
    }
}

fn exercise(bytes: Vec<u8>) {
    let memory = MemoryDevice::new(bytes.len() as u64);
    memory.write_at(0, &bytes).unwrap();
    let device: Device = std::sync::Arc::new(memory);

    // the first look is what a scan does with any drive
    let _ = FatxVolume::has_signature(device.as_ref());
    let Ok(mut volume) = FatxVolume::open(device, true) else {
        return;
    };
    OPENED.fetch_add(1, Ordering::Relaxed);
    let mut seen = 0;
    let top = volume.root();
    walk(&mut volume, top, 0, &mut seen);
    let _ = volume.label();
    let _ = volume.scan_free_space(|_| {});
    let _ = volume.check(false, |_| {});

    // writing to a damaged volume may well be refused, it must not blow up
    let root = volume.root();
    if let Ok(file) = volume.create_file(root, "added.bin") {
        let _ = volume.write(file, 0, &random_bytes(40_000, 5));
    }
    let _ = volume.create_directories("Folder1\\made\\here");
    if let Ok(Some(old)) = volume.find("Folder2\\file3.bin") {
        let _ = volume.delete(old);
    }
    let _ = volume.flush();
    let _ = volume.check(true, |_| {});

    // putting right whatever is left may be refused, it must not blow up or go on for ever
    let _ = volume.repair(|_| true, |_| {});
    let _ = volume.check(false, |_| {});
}

fn run(seed: u64, bytes: Vec<u8>) {
    let (done, wait) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        exercise(bytes);
        let _ = done.send(());
    });
    match wait.recv_timeout(Duration::from_secs(30)) {
        Ok(()) => worker.join().unwrap(),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            let why = worker.join().unwrap_err();
            let text = why
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| why.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_default();
            panic!("seed {seed}: the reader panicked: {text}");
        }
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("seed {seed}: the reader hung"),
    }
}

#[test]
fn the_undamaged_image_is_fine() {
    run(0, healthy_image());
}

#[test]
fn damaged_images_never_make_the_reader_panic_or_hang() {
    let healthy = healthy_image();
    for seed in 1..=400u64 {
        let mut bytes = healthy.clone();
        damage(&mut bytes, seed);
        run(seed, bytes);
    }
    // most of the damage is in a few bytes of a big image, so most still open
    assert!(
        OPENED.load(Ordering::Relaxed) > 200,
        "only {} of 400 could be opened",
        OPENED.load(Ordering::Relaxed)
    );
}
