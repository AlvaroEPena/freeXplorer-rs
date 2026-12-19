//! A changes file that is whatever the input says, for a drive that is always the same: opening
//! it read-only, opening it to write, reading through it, and applying it.
#![no_main]

use std::path::PathBuf;

use fx_core::device::BlockDevice;
use fx_core::overlay::OverlayDevice;
use libfuzzer_sys::fuzz_target;

fn scratch() -> PathBuf {
    let folder = if std::path::Path::new("/dev/shm").is_dir() {
        PathBuf::from("/dev/shm")
    } else {
        std::env::temp_dir()
    };
    folder.join(format!("fx-fuzz-{}.fxdiff", std::process::id()))
}

fn exercise(overlay: &OverlayDevice) {
    let _ = overlay.changed_count();
    let _ = overlay.changed_bytes();
    let _ = overlay.changed_chunks();
    let _ = overlay.made_for();
    let _ = overlay.connected_as();
    let _ = overlay.verify_base();
    let _ = overlay.verify_base_for_apply();
    let mut buffer = vec![0u8; 70_000];
    for offset in [
        0,
        4095,
        overlay.len() / 2,
        overlay.len().saturating_sub(buffer.len() as u64),
    ] {
        let _ = overlay.read_at(offset, &mut buffer);
    }
    let target = fx_fuzz::memory_device(&fx_fuzz::fxdiff_base_bytes());
    let _ = overlay.apply_to(target.as_ref());
}

fuzz_target!(|data: &[u8]| {
    if data.len() > 4 << 20 {
        return;
    }
    let path = scratch();
    if std::fs::write(&path, data).is_err() {
        return;
    }
    let base = fx_fuzz::memory_device(&fx_fuzz::fxdiff_base_bytes());
    if let Ok(overlay) = OverlayDevice::open_read_only_with_identity(base.clone(), &path, fx_fuzz::FXDIFF_KEY) {
        exercise(&overlay);
    }
    // opening it to write is another way in: it resumes, or refuses
    if let Ok(overlay) = OverlayDevice::open_with_identity(base, &path, fx_fuzz::FXDIFF_KEY) {
        let _ = overlay.write_at(12_345, b"written by the fuzzer");
        let _ = overlay.flush();
        exercise(&overlay);
    }
    let _ = std::fs::remove_file(&path);
});
