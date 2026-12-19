//! The scanner that tells what a drive is: an Xbox 360 hard drive, a USB drive, a memory unit, a
//! devkit drive or a single partition. It looks at fixed places, which the input is spread over.
#![no_main]

use std::sync::Arc;

use fx_core::device::{BlockDevice, Device, MemoryDevice};
use fx_core::xbox360::{layout, scanner};
use libfuzzer_sys::fuzz_target;

/// Where something tells what the drive is, on each of the kinds the scanner knows.
const PLACES: [u64; 15] = [
    0,
    0x2000,
    0x7F_F000,
    0x8_0000,
    0x0800_0400,
    0x0811_5200,
    0x1200_0400,
    0x2000_0000,
    0x8008_0000,
    0x1_0C08_0000,
    0x1_18EB_0000,
    0x1_20EB_0000,
    0x1_30EB_0000,
    0x0010_0000,
    0x4000,
];

fuzz_target!(|data: &[u8]| {
    let Some((&first, rest)) = data.split_first() else {
        return;
    };
    // The first byte says how big the drive claims to be: the size of what follows, as when it is
    // a single partition in a file, or a size at which the drives of a console have what they have
    let contiguous = first % 4 == 0;
    let length = match first % 4 {
        0 => rest.len() as u64,
        1 => 4 << 20,
        2 => 1 << 30,
        _ => layout::MINIMUM_DRIVE_LENGTH + (1 << 20),
    };
    if length > 64 << 20 && contiguous {
        return;
    }
    let memory = MemoryDevice::new(length);
    if contiguous {
        if !rest.is_empty() {
            let _ = memory.write_at(0, rest);
        }
    } else {
        for (n, chunk) in rest.chunks(4096).enumerate() {
            let at = PLACES[n % PLACES.len()];
            if at + chunk.len() as u64 <= length {
                let _ = memory.write_at(at, chunk);
            }
        }
    }
    let device: Device = Arc::new(memory);
    if let Ok(scan) = scanner::scan(device.as_ref()) {
        for partition in &scan.partitions {
            if let Ok(mut volume) = scanner::open_partition(&device, partition, false) {
                let root = volume.root();
                let _ = volume.children(root);
            }
        }
    }
});
