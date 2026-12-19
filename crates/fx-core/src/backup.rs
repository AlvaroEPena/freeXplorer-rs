//! A backup is an exact copy of a whole drive in one file, every sector from the first to the
//! last, so the security sector, the cache partitions and everything else comes along. Next to
//! it goes a small .sha256 file, which is how a damaged backup is spotted before it overwrites
//! a drive.

use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::copy::{self, Cancel, CopyOptions, Progress, ProgressSink};
use crate::device::{BlockDevice, FileDevice};
use crate::error::{Error, Result};
use crate::size;
use crate::sparse;

/// A restore writes in long runs, give the drive a chance to say it has caught up now and then.
const FLUSH_EVERY: u64 = 128 << 20;

#[derive(Debug, Clone, Copy)]
pub struct BackupOptions {
    pub verify: bool,
    pub sparse: bool,
    /// Recover readable sectors from a failing source device and zero-fill unreadable sectors.
    /// Such a backup is marked incomplete and cannot be restored without an explicit override.
    pub tolerate_read_errors: bool,
    /// With `tolerate_read_errors`: how much in a row may be unreadable before the backup gives up
    /// and is deleted. See `MAX_UNREADABLE_RUN`.
    pub max_unreadable_run: u64,
}

impl Default for BackupOptions {
    fn default() -> Self {
        BackupOptions {
            verify: true,
            sparse: true,
            tolerate_read_errors: false,
            max_unreadable_run: MAX_UNREADABLE_RUN,
        }
    }
}

#[derive(Debug, Clone)]
pub struct BackupResult {
    pub path: PathBuf,
    pub length: u64,
    pub sha256: String,
    pub verified: bool,
    /// The check read the file back after the system was asked to forget what it remembers of it,
    /// so it saw what reached the disk. False where that can't be done.
    pub read_back_uncached: bool,
    pub size_on_disk: u64,
    pub unreadable_ranges: usize,
    pub unreadable_bytes: u64,
}

pub struct RestoreOptions {
    pub verify: bool,
    /// How much of the start of the drive to leave as it is. The backup's own copy of that
    /// part is never written, and never read back either.
    pub skip_first_bytes: u64,
    /// Explicitly permit restoring a backup accompanied by a `.bad-sectors.txt` report.
    pub allow_incomplete: bool,
    /// Called once, right before the first byte goes to the drive. Until then a failure
    /// leaves it exactly as it was.
    pub writing_started: Option<Box<dyn FnOnce() + Send>>,
}

impl Default for RestoreOptions {
    fn default() -> Self {
        RestoreOptions {
            verify: true,
            skip_first_bytes: 0,
            allow_incomplete: false,
            writing_started: None,
        }
    }
}

/// `sha256` is of what was written, which is everything after `skip_first_bytes`.
#[derive(Debug, Clone)]
pub struct RestoreResult {
    pub length: u64,
    pub sha256: String,
    pub verified: bool,
    /// The check read the drive back after the system was asked to forget what it remembers of
    /// it, so it saw what reached the drive. False where that can't be done.
    pub read_back_uncached: bool,
    pub checksum_file_used: bool,
    pub skipped: u64,
}

/// What the operating system knows about the place a backup is going.
#[derive(Debug, Clone, Default)]
pub struct DestinationInfo {
    /// the drive or mount point, for messages
    pub root: String,
    pub free_bytes: Option<u64>,
    pub file_system: String,
    /// holes in a file cost nothing here
    pub supports_sparse: bool,
    /// the biggest file this file system takes, if it has a limit
    pub max_file_size: Option<u64>,
    pub network: bool,
}

/// Whether a backup can be written to the place that was picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DestinationCheck {
    pub problem: Option<String>,
    pub warning: Option<String>,
    pub free_bytes: u64,
    pub sparse: bool,
}

impl DestinationCheck {
    fn problem(text: impl Into<String>) -> Self {
        DestinationCheck {
            problem: Some(text.into()),
            warning: None,
            free_bytes: 0,
            sparse: false,
        }
    }
}

pub fn checksum_path(image: &Path) -> PathBuf {
    let mut name = image.as_os_str().to_os_string();
    name.push(".sha256");
    PathBuf::from(name)
}

/// Sidecar written when a tolerant backup had to zero-fill unreadable source ranges.
pub fn bad_sectors_path(image: &Path) -> PathBuf {
    let mut name = image.as_os_str().to_os_string();
    name.push(".bad-sectors.txt");
    PathBuf::from(name)
}

/// An incomplete marker is kept in the checksum file as well as the human-readable report.
/// This way moving or accidentally deleting only the report does not make a zero-filled image
/// look like a complete backup to `restore`.
pub fn is_incomplete_backup(image: &Path) -> bool {
    if bad_sectors_path(image).exists() {
        return true;
    }
    fs::read_to_string(checksum_path(image))
        .map(|text| {
            text.lines()
                .any(|line| line.trim() == "# FREEEXPLORER INCOMPLETE BACKUP")
        })
        .unwrap_or(false)
}

/// How much may be unreadable in a row before a tolerant backup gives up. A few bad sectors are
/// a failing drive. Tens of megabytes together is far more likely a cable that came out or a
/// drive that has stopped answering, and going on would mean asking for every sector of it.
pub const MAX_UNREADABLE_RUN: u64 = 64 << 20;

#[derive(Debug, Clone)]
struct BadRange {
    offset: u64,
    length: u64,
    detail: String,
}

fn record_bad_range(ranges: &mut Vec<BadRange>, offset: u64, length: u64, detail: String) {
    if let Some(last) = ranges.last_mut()
        && last.offset.saturating_add(last.length) == offset
        && last.detail == detail
    {
        last.length = last.length.saturating_add(length);
        return;
    }
    ranges.push(BadRange { offset, length, detail });
}

fn write_bad_report(path: &Path, ranges: &[BadRange]) -> Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let result = (|| -> Result<()> {
        writeln!(
            file,
            "INCOMPLETE BACKUP: unreadable source ranges were replaced with zero bytes."
        )?;
        writeln!(
            file,
            "Do not restore this image unless you explicitly accept the missing data."
        )?;
        for range in ranges {
            writeln!(
                file,
                "0x{:X}\t{}\t{}",
                range.offset,
                range.length,
                range.detail.replace(['\r', '\n', '\t'], " ")
            )?;
        }
        file.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        drop(file);
        let _ = fs::remove_file(path);
    }
    result
}

/// Copies what can be read, in two passes so that a failing drive is asked for the least it can
/// give first. The first pass takes every part that reads fine in one go, and leaves alone any
/// part it can't read whole. The second goes back to those, a sector at a time, and keeps what
/// reads and zero-fills what doesn't. That way the healthy majority is safe in the image before
/// the damaged parts, which are the ones that can make a drive give up, are asked for at all.
fn copy_tolerating_read_errors(
    source: &dyn BlockDevice,
    image: &dyn BlockDevice,
    length: u64,
    sparse: bool,
    progress: &mut dyn ProgressSink,
    cancel: &Cancel,
    max_unreadable_run: u64,
) -> Result<(String, Vec<BadRange>)> {
    const CHUNK: usize = 4 << 20;
    let sector = (source.sector_size() as usize).max(512);
    let mut buffer = vec![0u8; CHUNK];
    let mut hasher = Sha256::new();
    // the checksum is made as the copy goes while it stays in order, and from the finished image
    // once a part was left for the second pass
    let mut hash_in_order = true;
    let mut deferred: Vec<(u64, usize)> = Vec::new();
    let mut bad = Vec::new();
    let started = std::time::Instant::now();

    let mut done = 0u64;
    while done < length {
        cancel.check()?;
        let count = (buffer.len() as u64).min(length - done) as usize;
        if source.read_at(done, &mut buffer[..count]).is_ok() {
            if !(sparse && buffer[..count].iter().all(|b| *b == 0)) {
                image.write_at(done, &buffer[..count])?;
            }
            if hash_in_order {
                hasher.update(&buffer[..count]);
            }
        } else {
            deferred.push((done, count));
            hash_in_order = false;
        }
        done += count as u64;
        let seconds = started.elapsed().as_secs_f64().max(0.001);
        progress.report(&Progress {
            phase: "Reading the drive (tolerant mode)".into(),
            done,
            total: length,
            bytes_per_second: done as f64 / seconds,
        });
    }

    // second pass: the parts that didn't read whole, a sector at a time
    let deferred_total: u64 = deferred.iter().map(|(_, count)| *count as u64).sum();
    let mut deferred_done = 0u64;
    // unreadable bytes in a row, which a part that reads fine in between starts over
    let mut run = 0u64;
    let mut previous_end = None;
    let started = std::time::Instant::now();
    for &(offset, count) in &deferred {
        cancel.check()?;
        if previous_end != Some(offset) {
            run = 0;
        }
        let mut within = 0usize;
        while within < count {
            // a drive that takes seconds for every bad sector must still be stoppable
            cancel.check()?;
            let n = sector.min(count - within);
            match source.read_at(offset + within as u64, &mut buffer[within..within + n]) {
                Ok(()) => run = 0,
                Err(err) => {
                    buffer[within..within + n].fill(0);
                    record_bad_range(&mut bad, offset + within as u64, n as u64, err.to_string());
                    run += n as u64;
                    if run >= max_unreadable_run {
                        let start = offset + within as u64 + n as u64 - run;
                        return Err(Error::Backup(format!(
                            "{} in a row, starting at byte {start}, couldn't be read. The drive has probably stopped answering (a loose cable or no power) or is badly damaged. Check the connection and try again. For damage this big, a recovery tool such as ddrescue does a better job. The partly written backup was deleted.",
                            size::format(run)
                        )));
                    }
                }
            }
            within += n;
        }
        if !(sparse && buffer[..count].iter().all(|b| *b == 0)) {
            image.write_at(offset, &buffer[..count])?;
        }
        previous_end = Some(offset + count as u64);
        deferred_done += count as u64;
        let seconds = started.elapsed().as_secs_f64().max(0.001);
        progress.report(&Progress {
            phase: "Going back over the parts that couldn't be read".into(),
            done: deferred_done,
            total: deferred_total,
            bytes_per_second: deferred_done as f64 / seconds,
        });
    }
    image.flush()?;

    let unreadable_bytes: u64 = bad.iter().map(|range| range.length).sum();
    if unreadable_bytes >= length && length != 0 {
        return Err(Error::Backup(
            "Every source sector was unreadable; refusing to create an all-zero replacement backup.".into(),
        ));
    }
    let hash = if hash_in_order {
        hasher.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>()
    } else {
        copy::hash(image, length, progress, cancel, "Working out the checksum", 0)?
    };
    Ok((hash, bad))
}

pub fn check_destination(path: &Path, length: u64, info: impl FnOnce(&Path) -> DestinationInfo) -> DestinationCheck {
    let Ok(full) = std::path::absolute(path) else {
        return DestinationCheck::problem("That isn't a usable file name.");
    };
    if full.file_name().is_none() {
        return DestinationCheck::problem("That isn't a usable file name.");
    }
    match full.parent() {
        Some(folder) if folder.is_dir() => {}
        _ => return DestinationCheck::problem("That folder doesn't exist."),
    }
    if full.exists() {
        return DestinationCheck::problem("There's already something with that name.");
    }

    let info = info(&full);
    if info.network {
        return DestinationCheck {
            problem: None,
            warning: Some("This is a network location, so there's no way to tell how much room it has.".into()),
            free_bytes: 0,
            sparse: false,
        };
    }
    let Some(free) = info.free_bytes else {
        return DestinationCheck {
            problem: None,
            warning: Some("Couldn't tell how much room there is.".into()),
            free_bytes: 0,
            sparse: false,
        };
    };
    let root = &info.root;

    if info.max_file_size.is_some_and(|max| length > max) {
        return DestinationCheck {
            problem: Some(format!(
                "{root} is formatted as {}, which can't hold a file that big. Pick another drive.",
                info.file_system
            )),
            warning: None,
            free_bytes: free,
            sparse: false,
        };
    }

    if !info.supports_sparse {
        return if free < length {
            DestinationCheck {
                problem: Some(format!(
                    "{root} has {} free and a backup needs {}. This drive can't skip the empty parts of the backup.",
                    size::format(free),
                    size::format(length)
                )),
                warning: None,
                free_bytes: free,
                sparse: false,
            }
        } else {
            DestinationCheck {
                problem: None,
                warning: None,
                free_bytes: free,
                sparse: false,
            }
        };
    }

    if free < (64 << 20) {
        return DestinationCheck {
            problem: Some(format!("{root} is almost full.")),
            warning: None,
            free_bytes: free,
            sparse: true,
        };
    }
    let warning = (free < length).then(|| {
        format!(
            "The backup needs room for everything on the drive that isn't empty, up to {}. {root} has {} free. \
             If it runs out, the backup stops and the partial file is deleted.",
            size::format(length),
            size::format(free)
        )
    });
    DestinationCheck {
        problem: None,
        warning,
        free_bytes: free,
        sparse: true,
    }
}

pub fn create(
    source: &dyn BlockDevice,
    path: &Path,
    options: &BackupOptions,
    progress: &mut dyn ProgressSink,
    cancel: &Cancel,
) -> Result<BackupResult> {
    let length = source.len();
    let checksum = checksum_path(path);
    let report_path = bad_sectors_path(path);
    if checksum.exists() {
        return Err(Error::Backup(format!(
            "{} already exists; move it aside before creating a new backup",
            checksum.display()
        )));
    }
    if report_path.exists() {
        return Err(Error::Backup(format!(
            "{} already exists; move it aside before creating a new backup",
            report_path.display()
        )));
    }
    let mut created = false;
    let mut checksum_created = false;
    let mut report_created = false;
    let mut finished = false;

    let outcome = (|| -> Result<BackupResult> {
        // create_new, so a file that's already there is never touched
        let image = FileDevice::create_image(path, length, options.sparse)?;
        created = true;
        let (hash, bad_ranges) = if options.tolerate_read_errors {
            copy_tolerating_read_errors(
                source,
                &image,
                length,
                options.sparse,
                progress,
                cancel,
                options.max_unreadable_run,
            )?
        } else {
            (
                copy::copy(
                    source,
                    &image,
                    length,
                    &CopyOptions {
                        skip_zero_blocks: options.sparse,
                        flush_every: 0,
                    },
                    progress,
                    cancel,
                    "Copying the drive",
                    0,
                )?,
                Vec::new(),
            )
        };
        image.flush()?;
        drop(image);
        if !bad_ranges.is_empty() {
            write_bad_report(&report_path, &bad_ranges)?;
            report_created = true;
        }

        let mut read_back_uncached = false;
        if options.verify {
            let again = FileDevice::open(path, false)?;
            // the file was just written, so unless the system is told to forget it the read back
            // is answered from memory and says nothing about what reached the disk
            read_back_uncached = again.drop_cache().unwrap_or(false);
            let back = copy::hash(&again, length, progress, cancel, "Checking the backup", 0)?;
            if back != hash {
                return Err(Error::Backup(
                    "The backup file doesn't read back the same as the drive did, so it was deleted. \
                     The disk it was saved on may be failing, try saving it somewhere else."
                        .into(),
                ));
            }
        }

        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        // Never overwrite a checksum that was already at this path. In particular, a
        // failed backup must not delete or replace a sidecar belonging to another image.
        let mut checksum_file = OpenOptions::new().write(true).create_new(true).open(&checksum)?;
        checksum_created = true;
        checksum_file.write_all(format!("{hash}  {name}\n").as_bytes())?;
        if !bad_ranges.is_empty() {
            // GNU sha256sum -c ignores comment lines, while freeXplorer can use this marker
            // to refuse restores even if the detailed .bad-sectors.txt report is moved away.
            checksum_file.write_all(b"# FREEEXPLORER INCOMPLETE BACKUP\n")?;
        }
        checksum_file.sync_all()?;
        drop(checksum_file);
        let absolute_path = std::path::absolute(path)?;
        finished = true;
        Ok(BackupResult {
            path: absolute_path,
            length,
            sha256: hash,
            verified: options.verify,
            read_back_uncached,
            size_on_disk: sparse::size_on_disk(path).unwrap_or(length),
            unreadable_ranges: bad_ranges.len(),
            unreadable_bytes: bad_ranges.iter().map(|r| r.length).sum(),
        })
    })();

    if created && !finished {
        let _ = fs::remove_file(path);
    }
    if checksum_created && !finished {
        let _ = fs::remove_file(&checksum);
    }
    if report_created && !finished {
        let _ = fs::remove_file(&report_path);
    }
    outcome
}

pub fn restore(
    path: &Path,
    target: &dyn BlockDevice,
    mut options: RestoreOptions,
    progress: &mut dyn ProgressSink,
    cancel: &Cancel,
) -> Result<RestoreResult> {
    if !target.can_write() {
        return Err(Error::Unsupported(format!("{} was opened read-only", target.name())));
    }

    let report_path = bad_sectors_path(path);
    if is_incomplete_backup(path) && !options.allow_incomplete {
        return Err(Error::Backup(format!(
            "{} marks this as an incomplete backup with unreadable ranges. Refusing to restore it; inspect the report (if present) and explicitly use --allow-incomplete only if you accept zero-filled data.",
            report_path.display()
        )));
    }
    let image = FileDevice::open(path, false)?;
    let length = image.len();
    if length == 0 {
        return Err(Error::Backup("That backup file is empty.".into()));
    }
    if length > target.len() {
        return Err(Error::invalid(format!(
            "The backup is {} and the drive is only {}. A drive has to be at least as big as the one that was backed up.",
            size::format(length),
            size::format(target.len())
        )));
    }

    let skip = options.skip_first_bytes;
    if skip >= length {
        return Err(Error::invalid(format!(
            "The backup is only {}, there's nothing left to write after the first {}.",
            size::format(length),
            size::format(skip)
        )));
    }

    // a damaged backup is found out before the drive is touched
    let expected = read_checksum(path);
    if let Some(expected) = &expected {
        let before = copy::hash(&image, length, progress, cancel, "Checking the backup", 0)?;
        if &before != expected {
            return Err(Error::Backup(
                "The backup file doesn't match its checksum file, so it has been damaged since it was made. \
                 Nothing was written to the drive."
                    .into(),
            ));
        }
    }

    if let Some(started) = options.writing_started.take() {
        started();
    }
    let hash = copy::copy(
        &image,
        target,
        length,
        &CopyOptions {
            skip_zero_blocks: false,
            flush_every: FLUSH_EVERY,
        },
        progress,
        cancel,
        "Writing the drive",
        skip,
    )?;

    let mut read_back_uncached = false;
    if options.verify {
        // what was just written is also what the system remembers, so it is asked to forget it:
        // the check has to see what reached the drive
        target.flush()?;
        read_back_uncached = target.drop_cache().unwrap_or(false);
        let back = copy::hash(target, length, progress, cancel, "Checking the drive", skip)?;
        if back != hash {
            return Err(Error::Backup(
                "The drive doesn't read back the same as the backup. It was not copied correctly, so don't use it. \
                 Try again, and if it keeps happening the drive or its cable may be failing."
                    .into(),
            ));
        }
    }
    Ok(RestoreResult {
        length,
        sha256: hash,
        verified: options.verify,
        read_back_uncached,
        checksum_file_used: expected.is_some(),
        skipped: skip,
    })
}

/// The hash from the .sha256 file next to a backup, or None when there isn't one that makes sense.
pub fn read_checksum(image: &Path) -> Option<String> {
    let text = fs::read_to_string(checksum_path(image)).ok()?;
    text.lines().find_map(|line| {
        let line = line.trim();
        let head = line.get(..64)?;
        head.bytes()
            .all(|b| b.is_ascii_hexdigit())
            .then(|| head.to_ascii_lowercase())
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::copy::NoProgress;
    use crate::device::{Device, MemoryDevice, read_vec};

    fn drive(length: u64, seed: u8) -> MemoryDevice {
        let device = MemoryDevice::new(length);
        let data: Vec<u8> = (0..200_000u32)
            .map(|i| (i as u8).wrapping_mul(13).wrapping_add(seed))
            .collect();
        device.write_at(2000, &data[..2000]).unwrap();
        if length > (5 << 20) + 200_000 {
            device.write_at(5 << 20, &data).unwrap();
        }
        device.write_at(length - 512, &data[..512]).unwrap();
        device
    }

    struct ReadFault {
        inner: Device,
        bad_start: u64,
        bad_end: u64,
    }

    impl BlockDevice for ReadFault {
        fn name(&self) -> &str {
            self.inner.name()
        }
        fn len(&self) -> u64 {
            self.inner.len()
        }
        fn sector_size(&self) -> u32 {
            self.inner.sector_size()
        }
        fn can_write(&self) -> bool {
            self.inner.can_write()
        }
        fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
            let end = offset.saturating_add(buf.len() as u64);
            if offset < self.bad_end && end > self.bad_start {
                return Err(std::io::Error::other("simulated unreadable sector"));
            }
            self.inner.read_at(offset, buf)
        }
        fn write_at(&self, offset: u64, data: &[u8]) -> std::io::Result<()> {
            self.inner.write_at(offset, data)
        }
        fn flush(&self) -> std::io::Result<()> {
            self.inner.flush()
        }
    }

    #[test]
    fn tolerant_backup_reports_bad_ranges_and_restore_requires_override() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old-disk.img");
        let memory = Arc::new(drive(8 << 20, 11));
        let bad_start = (5 << 20) + 1024;
        let bad_len = 4096u64;
        let source: Device = Arc::new(ReadFault {
            inner: memory.clone(),
            bad_start,
            bad_end: bad_start + bad_len,
        });
        let result = create(
            source.as_ref(),
            &path,
            &BackupOptions {
                tolerate_read_errors: true,
                ..Default::default()
            },
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();
        assert_eq!(result.unreadable_bytes, bad_len);
        assert!(result.unreadable_ranges >= 1);
        let report = bad_sectors_path(&path);
        assert!(report.exists());

        let image = FileDevice::open(&path, false).unwrap();
        assert_eq!(
            read_vec(&image, bad_start, bad_len as usize).unwrap(),
            vec![0; bad_len as usize]
        );
        assert!(read_checksum(&path).is_some());
        assert!(is_incomplete_backup(&path));

        let target = MemoryDevice::new(8 << 20);
        let before = read_vec(&target, 0, 8 << 20).unwrap();
        let refused = restore(
            &path,
            &target,
            RestoreOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        );
        assert!(refused.is_err());
        assert_eq!(read_vec(&target, 0, 8 << 20).unwrap(), before);
        fs::remove_file(&report).unwrap();
        assert!(
            is_incomplete_backup(&path),
            "the checksum sidecar must retain the incomplete marker"
        );
        let still_refused = restore(
            &path,
            &target,
            RestoreOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        );
        assert!(
            still_refused.is_err(),
            "deleting the human-readable report must not bypass the guard"
        );

        let restored = restore(
            &path,
            &target,
            RestoreOptions {
                allow_incomplete: true,
                ..Default::default()
            },
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();
        assert!(restored.verified);
        assert_eq!(
            read_vec(&target, bad_start, bad_len as usize).unwrap(),
            vec![0; bad_len as usize]
        );
    }

    /// A drive with several places that can't be read, which also remembers what it was asked for.
    struct Damaged {
        inner: Device,
        bad: Vec<(u64, u64)>,
        reads: Mutex<Vec<(u64, usize)>>,
    }

    impl Damaged {
        fn new(length: u64, bad: Vec<(u64, u64)>) -> Damaged {
            Damaged {
                inner: Arc::new(drive(length, 4)),
                bad,
                reads: Mutex::new(Vec::new()),
            }
        }
    }

    impl BlockDevice for Damaged {
        fn name(&self) -> &str {
            "damaged"
        }
        fn len(&self) -> u64 {
            self.inner.len()
        }
        fn can_write(&self) -> bool {
            false
        }
        fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
            self.reads.lock().unwrap().push((offset, buf.len()));
            let end = offset + buf.len() as u64;
            if self.bad.iter().any(|&(start, stop)| offset < stop && start < end) {
                return Err(std::io::Error::other("simulated unreadable sector"));
            }
            self.inner.read_at(offset, buf)
        }
        fn write_at(&self, _offset: u64, _data: &[u8]) -> std::io::Result<()> {
            unreachable!()
        }
        fn flush(&self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn the_readable_parts_are_saved_before_the_damaged_ones_are_gone_over() {
        let dir = tempfile::tempdir().unwrap();
        let image = FileDevice::create_image(dir.path().join("copy.img"), 12 << 20, true).unwrap();
        // the damage is in the first 4 MiB, and the drive has two healthy ones after it
        let source = Damaged::new(12 << 20, vec![((1 << 20) + 1024, (1 << 20) + 4096)]);
        let (hash, bad) = copy_tolerating_read_errors(
            &source,
            &image,
            12 << 20,
            true,
            &mut NoProgress,
            &Cancel::new(),
            u64::MAX,
        )
        .unwrap();

        let reads = source.reads.lock().unwrap().clone();
        let last_whole = reads.iter().rposition(|&(_, len)| len == 4 << 20).unwrap();
        let first_sector = reads.iter().position(|&(_, len)| len == 512).unwrap();
        assert!(
            last_whole < first_sector,
            "the sectors were asked for before the healthy parts were read"
        );
        assert!(reads.iter().any(|&(offset, len)| offset == 8 << 20 && len == 4 << 20));

        // what was lost is what couldn't be read, and not a byte more
        assert_eq!(bad.iter().map(|r| r.length).sum::<u64>(), 3072);
        assert_eq!((bad[0].offset, bad[0].length), ((1 << 20) + 1024, 3072));
        let expected = Damaged::new(12 << 20, vec![]);
        let mut want = vec![0u8; 12 << 20];
        expected.read_at(0, &mut want).unwrap();
        want[(1 << 20) + 1024..(1 << 20) + 4096].fill(0);
        let mut got = vec![0u8; 12 << 20];
        image.read_at(0, &mut got).unwrap();
        assert!(got == want, "the image isn't what could be read");
        // the checksum is of the finished image, though the parts were not copied in order
        assert_eq!(
            hash,
            copy::hash(&image, 12 << 20, &mut NoProgress, &Cancel::new(), "", 0).unwrap()
        );
    }

    #[test]
    fn a_drive_without_damage_is_copied_in_one_pass_with_the_same_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let image = FileDevice::create_image(dir.path().join("copy.img"), 12 << 20, true).unwrap();
        let source = Damaged::new(12 << 20, vec![]);
        let (hash, bad) = copy_tolerating_read_errors(
            &source,
            &image,
            12 << 20,
            true,
            &mut NoProgress,
            &Cancel::new(),
            u64::MAX,
        )
        .unwrap();
        assert!(bad.is_empty());
        assert!(source.reads.lock().unwrap().iter().all(|&(_, len)| len == 4 << 20));
        assert_eq!(
            hash,
            copy::hash(&image, 12 << 20, &mut NoProgress, &Cancel::new(), "", 0).unwrap()
        );
    }

    #[test]
    fn how_much_in_a_row_may_be_unreadable_can_be_set() {
        let dir = tempfile::tempdir().unwrap();
        let bad = vec![(2 << 20, 4 << 20)]; // 2 MiB in a row
        let try_with = |name: &str, limit: u64| {
            let source = Damaged::new(8 << 20, bad.clone());
            create(
                &source,
                &dir.path().join(name),
                &BackupOptions {
                    tolerate_read_errors: true,
                    max_unreadable_run: limit,
                    ..Default::default()
                },
                &mut NoProgress,
                &Cancel::new(),
            )
        };
        let err = try_with("small.img", 1 << 20).unwrap_err().to_string();
        assert!(err.contains("in a row"), "{err}");
        assert!(!dir.path().join("small.img").exists());
        let done = try_with("big.img", 4 << 20).unwrap();
        assert_eq!(done.unreadable_bytes, 2 << 20);
        assert_eq!(BackupOptions::default().max_unreadable_run, MAX_UNREADABLE_RUN);
    }

    #[test]
    fn unreadable_places_with_healthy_parts_between_them_do_not_add_up() {
        let dir = tempfile::tempdir().unwrap();
        let image = FileDevice::create_image(dir.path().join("copy.img"), 12 << 20, true).unwrap();
        // 1 MiB at the end of the first 4 MiB and 1 MiB at the start of the third, with a healthy
        // 4 MiB between them: the longest stretch is 1 MiB, even though 2 MiB are lost
        let source = Damaged::new(12 << 20, vec![(3 << 20, 4 << 20), (8 << 20, 9 << 20)]);
        let (_, bad) = copy_tolerating_read_errors(
            &source,
            &image,
            12 << 20,
            true,
            &mut NoProgress,
            &Cancel::new(),
            (3 << 20) / 2,
        )
        .unwrap();
        assert_eq!(bad.iter().map(|r| r.length).sum::<u64>(), 2 << 20);

        // next to each other they are one stretch, and it is too long
        let image = FileDevice::create_image(dir.path().join("copy2.img"), 12 << 20, true).unwrap();
        let source = Damaged::new(12 << 20, vec![(3 << 20, 5 << 20)]);
        assert!(
            copy_tolerating_read_errors(
                &source,
                &image,
                12 << 20,
                true,
                &mut NoProgress,
                &Cancel::new(),
                (3 << 20) / 2,
            )
            .is_err()
        );
    }

    #[test]
    fn tolerant_copy_gives_up_when_too_much_in_a_row_is_unreadable() {
        let dir = tempfile::tempdir().unwrap();
        let image = FileDevice::create_image(dir.path().join("copy.img"), 8 << 20, true).unwrap();
        let memory: Device = Arc::new(drive(8 << 20, 3));
        // from 1 MiB to the end nothing can be read, as if the cable came out
        let source = ReadFault {
            inner: memory,
            bad_start: 1 << 20,
            bad_end: u64::MAX,
        };
        let err = copy_tolerating_read_errors(&source, &image, 8 << 20, true, &mut NoProgress, &Cancel::new(), 1 << 20)
            .unwrap_err()
            .to_string();
        assert!(err.contains("in a row"), "{err}");
        assert!(err.contains("starting at byte"), "{err}");
    }

    #[test]
    fn a_few_scattered_bad_sectors_do_not_reach_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let image = FileDevice::create_image(dir.path().join("copy.img"), 8 << 20, true).unwrap();
        let memory: Device = Arc::new(drive(8 << 20, 3));
        // 8 KiB unreadable, and the limit is a megabyte
        let source = ReadFault {
            inner: memory,
            bad_start: 3 << 20,
            bad_end: (3 << 20) + 8192,
        };
        let (_, bad) =
            copy_tolerating_read_errors(&source, &image, 8 << 20, true, &mut NoProgress, &Cancel::new(), 1 << 20)
                .unwrap();
        assert_eq!(bad.iter().map(|r| r.length).sum::<u64>(), 8192);
    }

    #[test]
    fn a_tolerant_backup_that_gives_up_leaves_no_files_behind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dead.img");
        // sparse memory: 100 MiB costs nothing, and more than the limit is unreadable
        let memory: Device = Arc::new(MemoryDevice::new(100 << 20));
        let source = ReadFault {
            inner: memory,
            bad_start: 1 << 20,
            bad_end: u64::MAX,
        };
        let err = create(
            &source,
            &path,
            &BackupOptions {
                tolerate_read_errors: true,
                ..Default::default()
            },
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("in a row"), "{err}");
        assert!(!path.exists());
        assert!(!checksum_path(&path).exists());
        assert!(!bad_sectors_path(&path).exists());
    }

    #[test]
    fn stopping_works_in_the_middle_of_a_run_of_bad_sectors() {
        struct StopsOnFirstFault {
            cancel: Cancel,
            reads_after_fault: AtomicUsize,
        }
        impl BlockDevice for StopsOnFirstFault {
            fn name(&self) -> &str {
                "stops"
            }
            fn len(&self) -> u64 {
                8 << 20
            }
            fn can_write(&self) -> bool {
                false
            }
            fn read_at(&self, _offset: u64, _buf: &mut [u8]) -> std::io::Result<()> {
                self.cancel.cancel();
                self.reads_after_fault.fetch_add(1, Ordering::SeqCst);
                Err(std::io::Error::other("simulated unreadable sector"))
            }
            fn write_at(&self, _offset: u64, _data: &[u8]) -> std::io::Result<()> {
                unreachable!()
            }
            fn flush(&self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let image = FileDevice::create_image(dir.path().join("copy.img"), 8 << 20, true).unwrap();
        let cancel = Cancel::new();
        let source = StopsOnFirstFault {
            cancel: cancel.clone(),
            reads_after_fault: AtomicUsize::new(0),
        };
        let result = copy_tolerating_read_errors(&source, &image, 8 << 20, true, &mut NoProgress, &cancel, u64::MAX);
        assert!(matches!(result, Err(Error::Cancelled)));
        // the chunk read, one sector, and then it noticed; it didn't go through the other 8191
        assert!(source.reads_after_fault.load(Ordering::SeqCst) <= 3);
    }

    /// Counts how often the system was asked to forget what it remembers of a drive, and what was
    /// read back after the last time.
    struct Forgetful {
        inner: MemoryDevice,
        can_forget: bool,
        asked: AtomicUsize,
        reads_after_forgetting: AtomicUsize,
    }

    impl Forgetful {
        fn new(inner: MemoryDevice, can_forget: bool) -> Forgetful {
            Forgetful {
                inner,
                can_forget,
                asked: AtomicUsize::new(0),
                reads_after_forgetting: AtomicUsize::new(0),
            }
        }
    }

    impl BlockDevice for Forgetful {
        fn name(&self) -> &str {
            "forgetful"
        }
        fn len(&self) -> u64 {
            self.inner.len()
        }
        fn can_write(&self) -> bool {
            true
        }
        fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
            if self.asked.load(Ordering::SeqCst) > 0 {
                self.reads_after_forgetting.fetch_add(1, Ordering::SeqCst);
            }
            self.inner.read_at(offset, buf)
        }
        fn write_at(&self, offset: u64, data: &[u8]) -> std::io::Result<()> {
            self.inner.write_at(offset, data)
        }
        fn flush(&self) -> std::io::Result<()> {
            Ok(())
        }
        fn drop_cache(&self) -> std::io::Result<bool> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            Ok(self.can_forget)
        }
    }

    #[test]
    fn a_restore_reads_the_drive_back_only_after_the_system_forgot_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("saved.img");
        let source = drive(8 << 20, 2);
        create(
            &source,
            &path,
            &BackupOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();

        // the check asks first, and everything it reads comes after
        let target = Forgetful::new(MemoryDevice::new(8 << 20), true);
        let done = restore(
            &path,
            &target,
            RestoreOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();
        assert!(done.verified && done.read_back_uncached);
        assert_eq!(target.asked.load(Ordering::SeqCst), 1);
        assert!(target.reads_after_forgetting.load(Ordering::SeqCst) > 0);
        assert_eq!(
            read_vec(&target, 2000, 2000).unwrap(),
            read_vec(&source, 2000, 2000).unwrap()
        );

        // where it can't be done the check still happens, and the result says it wasn't from the drive
        let target = Forgetful::new(MemoryDevice::new(8 << 20), false);
        let done = restore(
            &path,
            &target,
            RestoreOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();
        assert!(done.verified && !done.read_back_uncached);

        // no check, nothing to forget
        let target = Forgetful::new(MemoryDevice::new(8 << 20), true);
        let done = restore(
            &path,
            &target,
            RestoreOptions {
                verify: false,
                ..RestoreOptions::default()
            },
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();
        assert!(!done.verified && !done.read_back_uncached);
        assert_eq!(target.asked.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_backup_checks_the_file_after_the_system_forgot_it() {
        let dir = tempfile::tempdir().unwrap();
        let source = drive(8 << 20, 2);
        let checked = create(
            &source,
            &dir.path().join("a.img"),
            &BackupOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();
        // a file on Linux can be told to be forgotten, elsewhere the result says it couldn't
        assert!(checked.verified);
        assert_eq!(checked.read_back_uncached, cfg!(target_os = "linux"));
        let unchecked = create(
            &source,
            &dir.path().join("b.img"),
            &BackupOptions {
                verify: false,
                ..BackupOptions::default()
            },
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();
        assert!(!unchecked.verified && !unchecked.read_back_uncached);
    }

    #[test]
    fn a_backup_is_the_whole_drive_plus_a_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("saved.img");
        let source = drive(24 << 20, 1);
        let result = create(
            &source,
            &path,
            &BackupOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();

        assert_eq!(fs::metadata(&path).unwrap().len(), 24 << 20);
        assert!(result.verified);
        let sums = fs::read_to_string(dir.path().join("saved.img.sha256")).unwrap();
        assert_eq!(sums, format!("{}  saved.img\n", result.sha256));
        assert_eq!(read_checksum(&path).as_deref(), Some(result.sha256.as_str()));

        let image = FileDevice::open(&path, false).unwrap();
        assert_eq!(
            read_vec(&image, 5 << 20, 4096).unwrap(),
            read_vec(&source, 5 << 20, 4096).unwrap()
        );
    }

    #[test]
    fn a_file_that_is_already_there_is_never_touched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mine.img");
        fs::write(&path, "precious").unwrap();
        let source = drive(1 << 20, 1);
        assert!(
            create(
                &source,
                &path,
                &BackupOptions::default(),
                &mut NoProgress,
                &Cancel::new()
            )
            .is_err()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "precious");
    }

    #[test]
    fn a_backup_never_overwrites_or_deletes_an_existing_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("saved.img");
        let checksum = checksum_path(&path);
        fs::write(&checksum, "belongs to another image\n").unwrap();
        let source = drive(1 << 20, 7);

        let result = create(
            &source,
            &path,
            &BackupOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        );
        assert!(
            result.is_err(),
            "an existing checksum path must make backup creation fail"
        );
        assert!(!path.exists(), "the newly-created image should be cleaned up");
        assert_eq!(fs::read_to_string(&checksum).unwrap(), "belongs to another image\n");
    }

    #[test]
    fn a_stopped_backup_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stopped.img");
        let source = drive(24 << 20, 1);
        let cancel = Cancel::new();
        cancel.cancel();
        let result = create(&source, &path, &BackupOptions::default(), &mut NoProgress, &cancel);
        assert!(matches!(result, Err(Error::Cancelled)));
        assert!(!path.exists());
        assert!(!dir.path().join("stopped.img.sha256").exists());
    }

    #[test]
    fn a_restore_gives_an_exact_clone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.img");
        let source = drive(24 << 20, 1);
        create(
            &source,
            &path,
            &BackupOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();

        let target = drive(24 << 20, 99);
        let result = restore(
            &path,
            &target,
            RestoreOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();
        assert!(result.verified && result.checksum_file_used);
        assert_eq!(
            read_vec(&target, 0, 24 << 20).unwrap(),
            read_vec(&source, 0, 24 << 20).unwrap()
        );
    }

    #[test]
    fn a_bigger_drive_keeps_what_comes_after_the_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.img");
        create(
            &drive(8 << 20, 1),
            &path,
            &BackupOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();

        let target = MemoryDevice::new(12 << 20);
        target.write_at(10 << 20, &[0x77; 1000]).unwrap();
        restore(
            &path,
            &target,
            RestoreOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();
        assert_eq!(read_vec(&target, 10 << 20, 1000).unwrap(), vec![0x77; 1000]);
    }

    #[test]
    fn a_drive_that_is_too_small_is_refused_before_anything_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.img");
        create(
            &drive(8 << 20, 1),
            &path,
            &BackupOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();

        let target = drive(4 << 20, 5);
        let before = read_vec(&target, 0, 4 << 20).unwrap();
        let started = Arc::new(AtomicBool::new(false));
        let flag = started.clone();
        let options = RestoreOptions {
            writing_started: Some(Box::new(move || flag.store(true, Ordering::Relaxed))),
            ..Default::default()
        };
        assert!(restore(&path, &target, options, &mut NoProgress, &Cancel::new()).is_err());
        assert!(!started.load(Ordering::Relaxed));
        assert_eq!(read_vec(&target, 0, 4 << 20).unwrap(), before);
    }

    #[test]
    fn a_damaged_backup_is_refused_and_the_drive_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.img");
        create(
            &drive(8 << 20, 1),
            &path,
            &BackupOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();
        {
            let image = FileDevice::open(&path, true).unwrap();
            image.write_at((5 << 20) + 100, &[0xEE]).unwrap();
        }
        let target = drive(8 << 20, 5);
        let before = read_vec(&target, 0, 8 << 20).unwrap();
        let err = restore(
            &path,
            &target,
            RestoreOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("damaged"), "{err}");
        assert_eq!(read_vec(&target, 0, 8 << 20).unwrap(), before);
    }

    #[test]
    fn without_a_checksum_file_a_restore_still_works() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.img");
        create(
            &drive(8 << 20, 1),
            &path,
            &BackupOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();
        fs::remove_file(dir.path().join("a.img.sha256")).unwrap();
        let target = MemoryDevice::new(8 << 20);
        let result = restore(
            &path,
            &target,
            RestoreOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();
        assert!(!result.checksum_file_used);
    }

    #[test]
    fn the_start_of_the_drive_can_be_left_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.img");
        let source = drive(8 << 20, 1);
        create(
            &source,
            &path,
            &BackupOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();

        let target = drive(8 << 20, 50);
        let start = read_vec(&target, 0, 0x80000).unwrap();
        let options = RestoreOptions {
            skip_first_bytes: 0x80000,
            ..Default::default()
        };
        let result = restore(&path, &target, options, &mut NoProgress, &Cancel::new()).unwrap();
        assert_eq!(result.skipped, 0x80000);
        assert_eq!(read_vec(&target, 0, 0x80000).unwrap(), start);
        assert_eq!(
            read_vec(&target, 0x80000, 1 << 20).unwrap(),
            read_vec(&source, 0x80000, 1 << 20).unwrap()
        );
    }

    #[test]
    fn skipping_the_whole_drive_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.img");
        create(
            &drive(1 << 20, 1),
            &path,
            &BackupOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();
        let target = MemoryDevice::new(1 << 20);
        let options = RestoreOptions {
            skip_first_bytes: 1 << 20,
            ..Default::default()
        };
        assert!(restore(&path, &target, options, &mut NoProgress, &Cancel::new()).is_err());
    }

    #[test]
    fn a_bad_write_is_caught_by_the_read_back() {
        struct Flaky(Device);
        impl BlockDevice for Flaky {
            fn name(&self) -> &str {
                "flaky"
            }
            fn len(&self) -> u64 {
                self.0.len()
            }
            fn can_write(&self) -> bool {
                true
            }
            fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
                self.0.read_at(offset, buf)
            }
            fn write_at(&self, offset: u64, data: &[u8]) -> std::io::Result<()> {
                self.0.write_at(offset, data)?;
                if offset <= (6 << 20) && offset + data.len() as u64 > (6 << 20) {
                    self.0.write_at(6 << 20, &[0xFF ^ data[(6 << 20) - offset as usize]])?;
                }
                Ok(())
            }
            fn flush(&self) -> std::io::Result<()> {
                self.0.flush()
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.img");
        create(
            &drive(8 << 20, 1),
            &path,
            &BackupOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap();
        let target = Flaky(Arc::new(MemoryDevice::new(8 << 20)));
        let err = restore(
            &path,
            &target,
            RestoreOptions::default(),
            &mut NoProgress,
            &Cancel::new(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("doesn't read back the same"), "{err}");
    }

    #[test]
    fn checksum_files_are_read_in_the_sha256sum_layout() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.img");
        let hash = "AB".repeat(32);
        fs::write(checksum_path(&path), format!("{hash}  x.img\n")).unwrap();
        assert_eq!(read_checksum(&path), Some(hash.to_lowercase()));
        fs::write(checksum_path(&path), "not a hash\n").unwrap();
        assert_eq!(read_checksum(&path), None);
    }

    fn info(root: &str, free: u64, sparse: bool, max: Option<u64>) -> DestinationInfo {
        DestinationInfo {
            root: root.into(),
            free_bytes: Some(free),
            file_system: if max.is_some() { "FAT32" } else { "NTFS" }.into(),
            supports_sparse: sparse,
            max_file_size: max,
            network: false,
        }
    }

    #[test]
    fn bad_destinations_are_problems() {
        let dir = tempfile::tempdir().unwrap();
        let take = dir.path().join("taken.img");
        fs::write(&take, "x").unwrap();
        let ok = |_: &Path| info("C:\\", 1 << 40, true, None);
        assert!(
            check_destination(&take, 1 << 20, ok)
                .problem
                .unwrap()
                .contains("already something")
        );
        assert!(
            check_destination(&dir.path().join("no/such/folder/x.img"), 1 << 20, ok)
                .problem
                .unwrap()
                .contains("folder")
        );
        assert!(
            check_destination(&dir.path().join("fine.img"), 1 << 20, ok)
                .problem
                .is_none()
        );
    }

    #[test]
    fn not_enough_room_warns_where_sparse_files_work_and_blocks_elsewhere() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("x.img");
        let sparse = check_destination(&target, 100 << 30, |_| info("C:\\", 50 << 30, true, None));
        assert!(sparse.problem.is_none() && sparse.warning.is_some() && sparse.sparse);
        let plain = check_destination(&target, 100 << 30, |_| info("E:\\", 50 << 30, false, None));
        assert!(plain.problem.unwrap().contains("can't skip the empty parts"));
    }

    #[test]
    fn a_file_system_with_a_size_limit_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let check = check_destination(&dir.path().join("x.img"), 8 << 30, |_| {
            info("F:\\", 1 << 40, false, Some(0xFFFF_FFFF))
        });
        assert!(check.problem.unwrap().contains("FAT32"));
    }

    #[test]
    fn a_nearly_full_disk_is_a_problem() {
        let dir = tempfile::tempdir().unwrap();
        let check = check_destination(&dir.path().join("x.img"), 1 << 30, |_| {
            info("C:\\", 10 << 20, true, None)
        });
        assert!(check.problem.unwrap().contains("almost full"));
    }
}
