//! Mounts a real volume through FUSE and uses it the way programs do: from several threads at
//! once, with plenty of entries, and being unmounted from outside. These skip themselves where
//! FUSE isn't there (no driver, no /dev/fuse, or a container that isn't allowed to mount).
#![cfg(unix)]

use std::ffi::CString;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fx_core::device::{BlockDevice, Device, MemoryDevice};
use fx_core::fatx::{self, FatxVolume, FormatOptions};
use fx_mount::{MountOptions, Mounted};
use tempfile::TempDir;

const SIZE: u64 = 64 << 20;

fn fuse_available() -> bool {
    fx_mount::driver_installed()
        && fs::OpenOptions::new().read(true).write(true).open("/dev/fuse").is_ok()
        && unmount_command().is_some()
}

fn unmount_command() -> Option<&'static str> {
    ["fusermount3", "fusermount"]
        .into_iter()
        .find(|c| Command::new(c).arg("-V").output().is_ok())
}

fn new_device() -> Arc<MemoryDevice> {
    let device = Arc::new(MemoryDevice::new(SIZE));
    let shared: Device = device.clone();
    fatx::format(&shared, 0, SIZE, &FormatOptions::default(), |_| {}).unwrap();
    device
}

fn volume_of(device: &Arc<MemoryDevice>) -> FatxVolume {
    let shared: Device = device.clone();
    FatxVolume::open(shared, true).unwrap()
}

/// Mounts, or says why not and gives None, which the test takes as "nothing to do here".
fn try_mount(device: &Arc<MemoryDevice>, options: &MountOptions, cut_names: bool) -> Option<(TempDir, Mounted)> {
    mount_volume(device, options, cut_names, false)
}

/// Like `try_mount`, but counts the free space first, which is what the programs do before
/// they mount and what makes `df` mean something.
fn try_mount_counting_space(device: &Arc<MemoryDevice>) -> Option<(TempDir, Mounted)> {
    mount_volume(device, &MountOptions::default(), false, true)
}

fn mount_volume(
    device: &Arc<MemoryDevice>,
    options: &MountOptions,
    cut_names: bool,
    count_space: bool,
) -> Option<(TempDir, Mounted)> {
    if !fuse_available() {
        eprintln!("skipped: FUSE isn't usable here");
        return None;
    }
    let dir = TempDir::new().unwrap();
    let mut volume = volume_of(device);
    if count_space {
        volume.scan_free_space(|_| {}).unwrap();
    }
    volume.set_shorten_names(cut_names);
    match fx_mount::mount_with(volume, "Test", Some(dir.path().to_str().unwrap()), options) {
        Ok(mounted) => Some((dir, mounted)),
        Err(err) => {
            eprintln!("skipped: couldn't mount here: {err}");
            None
        }
    }
}

fn content(thread: usize, file: usize) -> Vec<u8> {
    let length = 1 + (thread * 7919 + file * 104_729) % 90_000;
    (0..length).map(|i| (i * 31 + thread * 17 + file) as u8).collect()
}

#[test]
fn many_threads_creating_and_copying_at_the_same_time() {
    let device = new_device();
    let Some((dir, mounted)) = try_mount(&device, &MountOptions::default(), false) else {
        return;
    };
    let root = dir.path().to_path_buf();

    std::thread::scope(|scope| {
        for thread in 0..8 {
            let root = root.clone();
            scope.spawn(move || {
                let folder = root.join(format!("thread{thread}"));
                fs::create_dir(&folder).unwrap();
                for file in 0..25 {
                    let path = folder.join(format!("file{file}.bin"));
                    let mut out = fs::File::create(&path).unwrap();
                    out.write_all(&content(thread, file)).unwrap();
                    drop(out);
                    // and straight back, while the others are busy
                    let mut back = Vec::new();
                    fs::File::open(&path).unwrap().read_to_end(&mut back).unwrap();
                    assert_eq!(back, content(thread, file), "thread {thread} file {file}");
                }
            });
        }
    });

    mounted.unmount().unwrap();
    drop(dir);

    // after unmounting, everything is on the volume and the volume is sound
    let mut volume = volume_of(&device);
    for thread in 0..8 {
        for file in 0..25 {
            let node = volume
                .find(&format!("thread{thread}\\file{file}.bin"))
                .unwrap()
                .unwrap_or_else(|| panic!("thread{thread}\\file{file}.bin is missing"));
            let wanted = content(thread, file);
            let mut got = vec![0u8; wanted.len()];
            assert_eq!(volume.read(node, 0, &mut got).unwrap(), wanted.len());
            assert_eq!(got, wanted);
        }
    }
    let report = volume.check(false, |_| {}).unwrap();
    assert!(
        report.is_clean(),
        "{:?}",
        report.issues.iter().map(|i| &i.message).collect::<Vec<_>>()
    );
    assert_eq!(report.files, 8 * 25);
}

#[test]
fn a_folder_with_a_lot_in_it() {
    let device = new_device();
    let Some((dir, mounted)) = try_mount(&device, &MountOptions::default(), false) else {
        return;
    };
    let folder = dir.path().join("many");
    fs::create_dir(&folder).unwrap();
    for i in 0..1500 {
        fs::write(folder.join(format!("entry{i:04}.txt")), format!("number {i}")).unwrap();
    }
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1500);
    assert_eq!(fs::read_to_string(folder.join("entry1234.txt")).unwrap(), "number 1234");
    for i in (0..1500).step_by(2) {
        fs::remove_file(folder.join(format!("entry{i:04}.txt"))).unwrap();
    }
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 750);

    mounted.unmount().unwrap();
    drop(dir);
    let mut volume = volume_of(&device);
    assert!(volume.check(false, |_| {}).unwrap().is_clean());
}

#[test]
fn owner_and_mask_show_up_on_everything() {
    let device = new_device();
    let options = MountOptions {
        uid: Some(4242),
        gid: Some(2424),
        mask: Some(0o077),
        fuse_options: vec!["noexec".into()],
    };
    let Some((dir, mounted)) = try_mount(&device, &options, false) else {
        return;
    };
    fs::create_dir(dir.path().join("folder")).unwrap();
    fs::write(dir.path().join("folder").join("file.bin"), b"abc").unwrap();

    for (path, mode) in [
        (dir.path().to_path_buf(), 0o700),
        (dir.path().join("folder"), 0o700),
        (dir.path().join("folder").join("file.bin"), 0o600),
    ] {
        let meta = fs::metadata(&path).unwrap();
        assert_eq!((meta.uid(), meta.gid()), (4242, 2424), "{}", path.display());
        assert_eq!(meta.permissions().mode() & 0o777, mode, "{}", path.display());
    }
    mounted.unmount().unwrap();
}

#[test]
fn the_default_mount_looks_as_it_always_did() {
    let device = new_device();
    let Some((dir, mounted)) = try_mount(&device, &MountOptions::default(), false) else {
        return;
    };
    fs::create_dir(dir.path().join("folder")).unwrap();
    fs::write(dir.path().join("file.bin"), b"abc").unwrap();
    assert_eq!(
        fs::metadata(dir.path().join("folder")).unwrap().permissions().mode() & 0o777,
        0o755
    );
    assert_eq!(
        fs::metadata(dir.path().join("file.bin")).unwrap().permissions().mode() & 0o777,
        0o644
    );
    mounted.unmount().unwrap();
}

#[test]
fn being_unmounted_from_outside_is_noticed_and_nothing_is_lost() {
    let device = new_device();
    let Some((dir, mounted)) = try_mount(&device, &MountOptions::default(), false) else {
        return;
    };
    fs::write(dir.path().join("kept.txt"), b"still here afterwards").unwrap();
    assert!(!mounted.finished());

    let status = Command::new(unmount_command().unwrap())
        .arg("-u")
        .arg(dir.path())
        .status()
        .unwrap();
    assert!(status.success());
    let started = Instant::now();
    while !mounted.finished() {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the unmount was never noticed"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // it can still be unmounted here, which is what saves what was left
    mounted.unmount().unwrap();
    let mut volume = volume_of(&device);
    let node = volume.find("kept.txt").unwrap().expect("the file is gone");
    let mut got = vec![0u8; 21];
    volume.read(node, 0, &mut got).unwrap();
    assert_eq!(got, b"still here afterwards");
}

#[test]
fn a_name_that_is_too_long_gets_the_error_programs_expect() {
    let device = new_device();
    let Some((dir, mounted)) = try_mount(&device, &MountOptions::default(), false) else {
        return;
    };
    let too_long = dir.path().join("x".repeat(43));
    for result in [fs::File::create(&too_long).map(drop), fs::create_dir(&too_long)] {
        let err = result.expect_err("a 43 character name has to be refused");
        assert_eq!(err.raw_os_error(), Some(libc::ENAMETOOLONG), "{err}");
    }
    // a bad character is still just invalid
    let err = fs::File::create(dir.path().join("a?b")).map(drop).unwrap_err();
    assert_eq!(err.raw_os_error(), Some(libc::EINVAL), "{err}");
    mounted.unmount().unwrap();
}

#[test]
fn with_cutting_on_a_long_name_works_and_two_long_names_stay_apart() {
    let device = new_device();
    let Some((dir, mounted)) = try_mount(&device, &MountOptions::default(), true) else {
        return;
    };
    let first = dir.path().join(format!("{}A", "same start ".repeat(6)));
    let second = dir.path().join(format!("{}B", "same start ".repeat(6)));
    fs::write(&first, b"first").unwrap();
    fs::write(&second, b"second").unwrap();
    // each long name still leads to its own file, not to the other one
    assert_eq!(fs::read(&first).unwrap(), b"first");
    assert_eq!(fs::read(&second).unwrap(), b"second");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    for entry in fs::read_dir(dir.path()).unwrap() {
        assert!(entry.unwrap().file_name().len() <= 42);
    }
    mounted.unmount().unwrap();

    let mut volume = volume_of(&device);
    assert!(volume.check(false, |_| {}).unwrap().is_clean());
    // the volume itself was never told to cut names, so it holds the short names
    assert!(volume.find(&format!("{}A", "same start ".repeat(6))).unwrap().is_none());
    let _ = Path::new("");
    assert_eq!(device.len(), SIZE);
}

// ---- heavier use ----

/// Bytes that don't repeat in any way a mistake could hide in.
fn noise(length: usize, seed: u64) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..length)
        .map(|_| {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            (state.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 56) as u8
        })
        .collect()
}

/// (clusters in use, bytes in a cluster), the way `df` gets them.
fn space_in_use(path: &Path) -> (u64, u64) {
    let path = CString::new(path.as_os_str().as_bytes()).unwrap();
    let mut stats: libc::statvfs = unsafe { std::mem::zeroed() };
    assert_eq!(unsafe { libc::statvfs(path.as_ptr(), &mut stats) }, 0);
    let (total, free, cluster) = (stats.f_blocks, stats.f_bfree, stats.f_frsize);
    (total - free, cluster)
}

/// `count` files created by `threads` threads at the same moment, then looked at after
/// unmounting and again after mounting a second time.
fn files_created_at_once(count: usize, threads: usize) {
    let device = new_device();
    let Some((dir, mounted)) = try_mount(&device, &MountOptions::default(), false) else {
        return;
    };
    let root = dir.path().to_path_buf();
    std::thread::scope(|scope| {
        for thread in 0..threads {
            let root = root.clone();
            scope.spawn(move || {
                for i in (thread..count).step_by(threads) {
                    fs::write(root.join(format!("ent{i}")), "TEST\n").unwrap();
                }
            });
        }
    });
    mounted.unmount().unwrap();
    drop(dir);

    // all of them reached the volume, and none was written over another
    let mut volume = volume_of(&device);
    let report = volume.check(false, |_| {}).unwrap();
    assert!(
        report.is_clean(),
        "{:?}",
        report.issues.iter().map(|i| &i.message).collect::<Vec<_>>()
    );
    assert_eq!(report.files, count as u64);
    drop(volume);

    // and a new mount lists them all
    let Some((dir, mounted)) = try_mount(&device, &MountOptions::default(), false) else {
        return;
    };
    let listed = fs::read_dir(dir.path())
        .unwrap()
        .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("ent"))
        .count();
    assert_eq!(listed, count);
    for i in [0, count / 2, count - 1] {
        assert_eq!(fs::read(dir.path().join(format!("ent{i}"))).unwrap(), b"TEST\n");
    }
    mounted.unmount().unwrap();
}

#[test]
fn a_hundred_files_created_at_once_are_all_there_after_a_remount() {
    files_created_at_once(100, 25);
}

#[test]
fn a_thousand_and_twenty_four_files_created_at_once_are_all_there_after_a_remount() {
    files_created_at_once(1024, 64);
}

#[test]
fn a_hundred_files_of_odd_sizes_are_what_df_and_du_say_they_are() {
    let device = new_device();
    let Some((dir, mounted)) = try_mount_counting_space(&device) else {
        return;
    };
    let folder = dir.path().join("test");
    fs::create_dir(&folder).unwrap();
    let (used_before, cluster) = space_in_use(dir.path());
    assert!(cluster >= 512);

    let mut sizes = Vec::new();
    for n in 0..100usize {
        // between 1 KiB and 600 KiB, plus 256 bytes
        let size = (1 + (n * 7919 + 13) % 600) * 1024 + 256;
        fs::write(folder.join(format!("ent{n}")), noise(size, n as u64)).unwrap();
        let meta = fs::metadata(folder.join(format!("ent{n}"))).unwrap();
        assert_eq!(meta.len(), size as u64, "ent{n}");
        sizes.push(size);
    }

    // what the files add up to, counted in clusters like the volume does
    let wanted: u64 = sizes.iter().map(|&s| (s as u64).div_ceil(cluster)).sum();
    let (used_after, _) = space_in_use(dir.path());
    assert_eq!(used_after - used_before, wanted);
    // and `du`, which adds up what every file claims to occupy, says the same
    let du: u64 = fs::read_dir(&folder)
        .unwrap()
        .map(|e| fs::metadata(e.unwrap().path()).unwrap().blocks() * 512)
        .sum();
    assert_eq!(du, wanted * cluster);

    mounted.unmount().unwrap();
    drop(dir);
    let mut volume = volume_of(&device);
    assert!(volume.check(false, |_| {}).unwrap().is_clean());
}

#[test]
fn several_files_open_at_once_in_different_modes() {
    let device = new_device();
    let Some((dir, mounted)) = try_mount(&device, &MountOptions::default(), false) else {
        return;
    };
    let original = noise(30_000, 99);
    let paths: Vec<_> = (1..=5).map(|n| dir.path().join(format!("m{n}"))).collect();
    for path in &paths {
        fs::write(path, &original).unwrap();
    }

    // three open for reading and writing, one for reading, one that starts over
    let open = |path: &Path| fs::OpenOptions::new().read(true).write(true).open(path).unwrap();
    let mut m1 = open(&paths[0]);
    let mut m2 = open(&paths[1]);
    let mut m3 = open(&paths[2]);
    let mut m4 = fs::File::open(&paths[3]).unwrap();
    let mut m5 = fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(&paths[4])
        .unwrap();
    // and a second way into the first one, which only looks
    let mut m1_looking = fs::File::open(&paths[0]).unwrap();

    m1.seek(SeekFrom::End(0)).unwrap();
    m1.write_all(b"added through m1").unwrap();
    m2.write_all(b"OVER").unwrap();
    m3.seek(SeekFrom::Start(10_000)).unwrap();
    m3.write_all(&[0xEE; 5000]).unwrap();
    m5.write_all(b"fresh start").unwrap();
    let mut seen = Vec::new();
    m4.read_to_end(&mut seen).unwrap();
    assert_eq!(seen, original);

    // the one that only looks sees what the other wrote, as soon as it was written
    m1.flush().unwrap();
    let mut through_the_other = Vec::new();
    m1_looking.read_to_end(&mut through_the_other).unwrap();
    assert_eq!(&through_the_other[..30_000], &original[..]);
    assert_eq!(&through_the_other[30_000..], b"added through m1");

    // closed in the opposite order they were opened
    drop(m1_looking);
    drop(m5);
    drop(m4);
    drop(m3);
    drop(m2);
    drop(m1);

    let mut want1 = original.clone();
    want1.extend_from_slice(b"added through m1");
    let mut want2 = original.clone();
    want2[..4].copy_from_slice(b"OVER");
    let mut want3 = original.clone();
    want3[10_000..15_000].fill(0xEE);
    assert_eq!(fs::read(&paths[0]).unwrap(), want1);
    assert_eq!(fs::read(&paths[1]).unwrap(), want2);
    assert_eq!(fs::read(&paths[2]).unwrap(), want3);
    assert_eq!(fs::read(&paths[3]).unwrap(), original);
    assert_eq!(fs::read(&paths[4]).unwrap(), b"fresh start");

    mounted.unmount().unwrap();
    drop(dir);
    let mut volume = volume_of(&device);
    assert!(volume.check(false, |_| {}).unwrap().is_clean());
}

#[test]
fn copies_made_inside_the_mount_all_at_once() {
    let device = new_device();
    let Some((dir, mounted)) = try_mount(&device, &MountOptions::default(), false) else {
        return;
    };
    let size = 2 * 1024 * 1024 + 256;
    let root = dir.path().to_path_buf();
    for n in 0..10 {
        fs::write(root.join(format!("r{n}")), noise(size, n)).unwrap();
        assert_eq!(fs::metadata(root.join(format!("r{n}"))).unwrap().len(), size as u64);
    }

    std::thread::scope(|scope| {
        for n in 0..10 {
            let root = root.clone();
            scope.spawn(move || {
                fs::copy(root.join(format!("r{n}")), root.join(format!("w{n}"))).unwrap();
            });
        }
    });
    for n in 0..10 {
        let original = fs::read(root.join(format!("r{n}"))).unwrap();
        assert!(original == noise(size, n), "r{n} changed");
        assert!(
            fs::read(root.join(format!("w{n}"))).unwrap() == original,
            "w{n} isn't a copy of r{n}"
        );
    }

    mounted.unmount().unwrap();
    drop(dir);
    let mut volume = volume_of(&device);
    let report = volume.check(false, |_| {}).unwrap();
    assert!(report.is_clean());
    assert_eq!(report.files, 20);
}
