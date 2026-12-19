//! A FATX volume that is whatever the input says: opening it, walking and reading what is in
//! it, checking it, looking for what was deleted, and repairing it, which writes.
#![no_main]

use fx_core::fatx::{FatxVolume, FindOptions, NodeId, ProposalKind};
use libfuzzer_sys::fuzz_target;

/// Looks at everything that can be reached, for a while.
fn walk(volume: &mut FatxVolume) {
    let mut pending = vec![volume.root()];
    let mut seen = 0;
    while let Some(folder) = pending.pop() {
        let Ok(children) = volume.children(folder) else {
            continue;
        };
        for child in children {
            seen += 1;
            if seen > 3000 {
                return;
            }
            if child.is_directory {
                pending.push(child.id);
            } else {
                read_some(volume, child.id, child.size);
            }
        }
    }
}

fn read_some(volume: &mut FatxVolume, file: NodeId, size: u64) {
    let mut buffer = [0u8; 8192];
    for offset in [0, size / 2, size.saturating_sub(100)] {
        let _ = volume.read(file, offset, &mut buffer);
    }
}

fuzz_target!(|data: &[u8]| {
    if data.len() > 8 << 20 {
        return;
    }
    let device = fx_fuzz::memory_device(data);
    let Ok(mut volume) = FatxVolume::open(device, true) else {
        return;
    };
    walk(&mut volume);
    let _ = volume.check(false, |_| {});
    let _ = volume.find_deleted(FindOptions::default());
    // everything is said yes to except throwing data away, which is what `fsck --fix --yes` does
    let _ = volume.repair(|proposal| proposal.kind != ProposalKind::FreeLeakedChains, |_| {});
    walk(&mut volume);
    let _ = volume.check(false, |_| {});
});
