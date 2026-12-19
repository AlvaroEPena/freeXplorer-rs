//! What the fuzz targets and the program that makes their seeds have in common.

use std::sync::Arc;

use fx_core::device::{BlockDevice, Device, MemoryDevice};

/// The key the changes files of the `fxdiff_reader` target are tied to.
pub const FXDIFF_KEY: &str = "fuzz";

/// How long the drive the changes files are for is.
pub const FXDIFF_BASE_LENGTH: u64 = 1 << 20;

/// What is on that drive. It is always the same, so that a changes file that is right for it
/// stays right, and the fuzzer starts from files that are worth changing.
pub fn fxdiff_base_bytes() -> Vec<u8> {
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut bytes = vec![0u8; FXDIFF_BASE_LENGTH as usize];
    for chunk in bytes.chunks_mut(8) {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        let word = state.wrapping_mul(0x2545_F491_4F6C_DD1D).to_le_bytes();
        chunk.copy_from_slice(&word[..chunk.len()]);
    }
    bytes
}

/// A drive in memory that holds these bytes.
pub fn memory_device(bytes: &[u8]) -> Device {
    let memory = MemoryDevice::new(bytes.len() as u64);
    if !bytes.is_empty() {
        memory
            .write_at(0, bytes)
            .expect("a drive in memory takes what fits in it");
    }
    Arc::new(memory)
}

/// The whole of a device.
pub fn all_of(device: &dyn BlockDevice) -> Vec<u8> {
    let mut bytes = vec![0u8; device.len() as usize];
    device.read_at(0, &mut bytes).expect("a drive in memory can be read");
    bytes
}
