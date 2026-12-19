//! What the tests of this crate that need a damaged volume have in common.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{self, Cursor};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use fx_core::copy::Cancel;
use fx_core::device::{BlockDevice, Device, MemoryDevice, SectorAligned, SectorIo};
use fx_core::fatx::{self, FatxVolume, Flavor, FormatOptions};

use crate::{Context, run};

/// A volume where the entry of `\A\B` points at the cluster of `\A`, so that going down from `\A`
/// never comes to an end: `\A` holds `B` and `f.txt`, and so does `\A\B`, and so does `\A\B\B`.
/// It is what `fsck` calls a cluster that is used by another file or loops back.
pub(crate) fn looped_volume() -> FatxVolume {
    let length = 1u64 << 20;
    let memory = Arc::new(MemoryDevice::new(length));
    let device: Device = memory.clone();
    fatx::format(
        &device,
        0,
        length,
        &FormatOptions {
            flavor: Flavor::Xbox360,
            sectors_per_cluster: 8,
            volume_id: Some(1),
            label: None,
        },
        |_| {},
    )
    .unwrap();
    {
        let mut volume = FatxVolume::open(device.clone(), true).unwrap();
        let root = volume.root();
        let a = volume.create_directory(root, "A").unwrap();
        volume.create_directory(a, "B").unwrap();
        let file = volume.create_file(a, "f.txt").unwrap();
        volume.write(file, 0, b"data").unwrap();
        volume.close().unwrap();
    }
    let mut bytes = vec![0u8; length as usize];
    memory.read_at(0, &mut bytes).unwrap();
    // name length 1, the attribute of a folder, and the name
    let entry = |name: u8| bytes.windows(3).position(|window| window == [1, 0x10, name]).unwrap();
    let (a, b) = (entry(b'A'), entry(b'B'));
    // after the 42 bytes of the name, the cluster the entry starts at
    let a_cluster: [u8; 4] = bytes[a + 0x2C..a + 0x30].try_into().unwrap();
    memory.write_at((b + 0x2C) as u64, &a_cluster).unwrap();
    FatxVolume::open(device, true).unwrap()
}

thread_local! {
    static DEVICES: RefCell<HashMap<String, Device>> = RefCell::new(HashMap::new());
}

/// Makes `name` something the command line can be given as a drive, in the tests of this thread.
pub(crate) fn register(name: &str, device: Device) {
    DEVICES.with(|devices| devices.borrow_mut().insert(name.to_string(), device));
}

pub(crate) fn registered(spec: &str) -> Option<Device> {
    DEVICES.with(|devices| devices.borrow().get(spec).cloned())
}

/// A drive that only does whole sectors, as a drive with 4096-byte sectors does. An access that
/// isn't whole sectors is an error and is counted, so nothing reaches it without going through
/// `SectorAligned`, which is how the program touches a drive. Some of it can be made unreadable.
pub(crate) struct Drive {
    memory: MemoryDevice,
    sector: u32,
    /// Accesses that weren't whole sectors.
    pub misaligned: AtomicUsize,
    /// Reads that failed because they touched what is unreadable.
    pub failed_reads: AtomicUsize,
    unreadable: Mutex<Vec<(u64, u64)>>,
}

impl Drive {
    pub fn unreadable(&self, from: u64, to: u64) {
        self.unreadable.lock().unwrap().push((from, to));
    }

    /// Every byte of the drive, as it is.
    pub fn bytes(&self) -> Vec<u8> {
        let mut bytes = vec![0u8; self.memory.len() as usize];
        self.memory.read_at(0, &mut bytes).unwrap();
        bytes
    }

    fn check(&self, offset: u64, len: usize) -> io::Result<()> {
        if !offset.is_multiple_of(self.sector as u64) || !len.is_multiple_of(self.sector as usize) {
            self.misaligned.fetch_add(1, Ordering::SeqCst);
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{len} bytes at {offset} aren't whole {}-byte sectors", self.sector),
            ));
        }
        Ok(())
    }
}

struct Handle(Arc<Drive>);

impl SectorIo for Handle {
    fn name(&self) -> &str {
        "four-k-drive"
    }
    fn len(&self) -> u64 {
        self.0.memory.len()
    }
    fn sector_size(&self) -> u32 {
        self.0.sector
    }
    fn can_write(&self) -> bool {
        true
    }
    fn read_sectors(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        self.0.check(offset, buf.len())?;
        let end = offset + buf.len() as u64;
        if self
            .0
            .unreadable
            .lock()
            .unwrap()
            .iter()
            .any(|&(from, to)| offset < to && end > from)
        {
            self.0.failed_reads.fetch_add(1, Ordering::SeqCst);
            return Err(io::Error::other("simulated unreadable sector"));
        }
        self.0.memory.read_at(offset, buf)
    }
    fn write_sectors(&self, offset: u64, data: &[u8]) -> io::Result<()> {
        self.0.check(offset, data.len())?;
        self.0.memory.write_at(offset, data)
    }
    fn flush(&self) -> io::Result<()> {
        Ok(())
    }
}

/// A drive with these sectors that holds one empty FATX volume, as `new-image --partition` makes,
/// and that the command line can be given as `name`.
pub(crate) fn drive_with_volume(name: &str, length: u64, sector: u32) -> Arc<Drive> {
    let (drive, device) = blank_drive(name, length, sector);
    fatx::format(
        &device,
        0,
        length,
        &FormatOptions {
            flavor: Flavor::Xbox360,
            sectors_per_cluster: 32,
            volume_id: Some(7),
            label: None,
        },
        |_| {},
    )
    .unwrap();
    drive
}

/// A drive with these sectors that has nothing on it, that the command line can be given as `name`.
pub(crate) fn blank_drive(name: &str, length: u64, sector: u32) -> (Arc<Drive>, Device) {
    let drive = Arc::new(Drive {
        memory: MemoryDevice::new(length),
        sector,
        misaligned: AtomicUsize::new(0),
        failed_reads: AtomicUsize::new(0),
        unreadable: Mutex::new(Vec::new()),
    });
    let device: Device = Arc::new(SectorAligned::new(Handle(drive.clone())));
    register(name, device.clone());
    (drive, device)
}

pub(crate) struct Ran {
    pub code: i32,
    pub out: String,
    pub err: String,
}

/// Runs the command line program as the tests of `tests/cli.rs` do.
pub(crate) fn exec(args: &[&str]) -> Ran {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut stdin = Cursor::new(Vec::new());
    let code = {
        let mut ctx = Context {
            out: &mut out,
            err: &mut err,
            input: &mut stdin,
            cancel: Cancel::new(),
        };
        run(&args, &mut ctx)
    };
    Ran {
        code,
        out: String::from_utf8_lossy(&out).into_owned(),
        err: String::from_utf8_lossy(&err).into_owned(),
    }
}
