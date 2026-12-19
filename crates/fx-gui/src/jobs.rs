//! Everything that touches a drive happens on a thread of its own and reports back with messages,
//! so the window never stops responding while a backup runs.

use std::collections::HashMap;
use std::io::{self, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use fx_core::Error;
use fx_core::backup::{self, BackupOptions, RestoreOptions};
use fx_core::copy::{Cancel, Progress};
use fx_core::device::{Device, FileDevice};
use fx_core::fatx::{self, FormatOptions};
use fx_core::overlay::OverlayDevice;
use fx_core::size;
use fx_core::usb::UsbDataDevice;
use fx_core::xbox360::formatter::{self, HddFormatOptions};
use fx_core::xbox360::scanner::{self, DetectedPartition, DriveKind};
use fx_core::xbox360::security::{self, SecuritySector};
use fx_platform::{DiskInfo, KeepAwake, safety};

use crate::model::{
    BackupRequest, ChangesForm, FormatRequest, LabelInfo, Loaded, MountChoices, MountState, PartRow, RestoreInfo,
    RestoreRequest, SourceKind, SourceRow, drive_summary,
};

/// What a worker tells the window.
pub enum Msg {
    Progress {
        fraction: f64,
        status: Option<String>,
    },
    Log(String),
    Status(String),
    Disks(Vec<DiskInfo>),
    Polled(Vec<DiskInfo>),
    Loaded {
        key: String,
        result: Result<Loaded, String>,
    },
    Mounted {
        key: String,
        part_id: String,
        result: Result<(fx_mount::Mounted, String), String>,
    },
    Unmounted {
        key: String,
        part_id: String,
        result: Result<(), String>,
    },
    Text {
        title: String,
        text: String,
    },
    Error(String),
    Reload(String),
    OpenRestore(RestoreInfo),
    OpenLabel(LabelInfo),
    DriverInstalled {
        restart_needed: bool,
    },
    /// the job is over, successfully or not
    Done,
}

/// What a worker uses to talk back.
#[derive(Clone)]
pub struct Reporter {
    tx: Sender<Msg>,
    egui: eframe::egui::Context,
    pub cancel: Cancel,
}

impl Reporter {
    pub fn new(tx: Sender<Msg>, egui: eframe::egui::Context, cancel: Cancel) -> Reporter {
        Reporter { tx, egui, cancel }
    }

    pub fn send(&self, msg: Msg) {
        let _ = self.tx.send(msg);
        self.egui.request_repaint();
    }

    pub fn log(&self, text: impl Into<String>) {
        self.send(Msg::Log(text.into()));
    }

    pub fn progress(&self, fraction: f64, status: Option<String>) {
        self.send(Msg::Progress { fraction, status });
    }

    /// For `copy` and `backup`, which report as they go.
    pub fn copy_progress(&self) -> impl FnMut(&Progress) + use<> {
        let me = self.clone();
        move |p: &Progress| me.progress(p.fraction(), Some(format!("{} ({})", p.phase, p.summary())))
    }
}

/// Runs work on its own thread. A panic in it becomes an error message instead of a frozen window.
pub fn spawn(reporter: &Reporter, work: impl FnOnce(&Reporter) + Send + 'static) {
    let reporter = reporter.clone();
    std::thread::spawn(move || {
        if let Err(panic) = catch_unwind(AssertUnwindSafe(|| work(&reporter))) {
            let what = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "something unexpected".into());
            reporter.send(Msg::Error(format!("freeXplorer-rs hit a bug: {what}")));
        }
        reporter.send(Msg::Done);
    });
}

fn describe(err: impl std::fmt::Display) -> String {
    err.to_string()
}

pub fn open(source: &SourceRow, writable: bool) -> Result<Device, String> {
    match source.kind {
        SourceKind::Disk => {
            let disk = source.disk.as_ref().ok_or("that disk is gone")?;
            fx_platform::open_disk(disk, writable).map_err(describe)
        }
        SourceKind::Image => {
            let path = source.image.as_ref().ok_or("that file is gone")?;
            Ok(Arc::new(FileDevice::open(path, writable).map_err(describe)?))
        }
        SourceKind::Usb => {
            let folder = source.usb.as_ref().ok_or("that folder is gone")?;
            Ok(Arc::new(UsbDataDevice::open(folder, writable).map_err(describe)?))
        }
    }
}

/// Like `open`, but with the changes file on top when there is one. The drive underneath is only
/// ever read then, even when `writable` is true, which is the whole point of try-out mode.
pub fn open_with_changes(
    r: &Reporter,
    source: &SourceRow,
    writable: bool,
    changes: Option<&Path>,
) -> Result<Device, String> {
    let Some(path) = changes else {
        return open(source, writable);
    };
    if !writable && !path.exists() {
        return Err(format!(
            "{} doesn't exist yet. Mount once with \"Allow writing\" ticked to make it.",
            path.display()
        ));
    }
    if let Some(image) = &source.image
        && let (Ok(a), Ok(b)) = (std::fs::canonicalize(image), std::fs::canonicalize(path))
        && a == b
    {
        return Err("The changes file can't be the backup file itself, give it another name.".into());
    }
    let base = open(source, false)?;
    let identity = match source.kind {
        SourceKind::Disk => source.disk.as_ref().ok_or("that disk is gone")?.drive_identity(),
        SourceKind::Image => fx_platform::image_drive_identity(
            source.image.as_ref().ok_or("that image is gone")?,
            base.len(),
            base.sector_size(),
        ),
        SourceKind::Usb => {
            fx_platform::usb_drive_identity(source.usb.as_ref().ok_or("that folder is gone")?, base.len())
        }
    };
    let overlay = if writable {
        OverlayDevice::open_with_drive(base, path, &identity)
    } else {
        OverlayDevice::open_read_only_with_drive(base, path, &identity)
    }
    .map_err(|e| format!("Can't use {} for the changes: {e}", path.display()))?;
    // the same drive on another port, a copy of it or an image that was moved: it fits, and it
    // is worth knowing before something is changed in it
    if overlay.connected_differently()
        && let Some(made_for) = overlay.made_for()
    {
        r.log(format!(
            "{} was made for {made_for}. This is {}, and what is stored on it matches, so the changes are used.",
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            overlay.connected_as()
        ));
    }
    Ok(Arc::new(overlay))
}

// ---- looking ----

pub fn list_disks(r: &Reporter) {
    r.progress(0.0, Some("Looking for drives...".into()));
    let disks = fx_platform::list_disks();
    r.log(if disks.is_empty() {
        "No physical disks found.".to_string()
    } else {
        format!("Found {} disk{}.", disks.len(), if disks.len() == 1 { "" } else { "s" })
    });
    r.send(Msg::Disks(disks));
}

pub fn read_source(r: &Reporter, source: SourceRow) {
    r.progress(0.0, Some(format!("Reading {}...", source.title)));
    let result = (|| -> Result<Loaded, String> {
        let device = open(&source, false)?;
        let scan = scanner::scan(device.as_ref()).map_err(describe)?;
        let partitions = scan
            .partitions
            .iter()
            .map(|p| describe_partition(&device, p))
            .collect::<Vec<_>>();
        Ok(Loaded { scan, partitions })
    })();
    if let Ok(loaded) = &result {
        let usable = loaded.partitions.iter().filter(|p| p.can_mount()).count();
        // "you can format it" is no advice for a USB drive, that isn't formatted here
        let summary = if source.kind == SourceKind::Usb && loaded.scan.kind == DriveKind::Unknown {
            format!(
                "{}: no Xbox 360 partition is where a console puts one on a USB drive. \"info --find-volumes\" in the command line tool shows where its volumes are.",
                source.title
            )
        } else {
            drive_summary(&source.title, &loaded.scan, usable)
        };
        r.send(Msg::Status(summary.clone()));
        r.log(summary);
    }
    r.send(Msg::Loaded {
        key: source.key.clone(),
        result,
    });
}

fn describe_partition(device: &Device, p: &DetectedPartition) -> PartRow {
    let mut format = String::new();
    if p.can_mount() {
        match scanner::open_partition(device, p, false).map(|v| {
            let kind = if v.flavor() == fatx::Flavor::Xbox360 {
                "XTAF"
            } else {
                "FATX"
            };
            format!(
                "{kind}, {} KB clusters, FAT{}",
                v.cluster_size() / 1024,
                v.geometry().fat_entry_size * 8
            )
        }) {
            Ok(text) => format = text,
            Err(err) => format = format!("Looks damaged: {err}"),
        }
    }
    PartRow {
        detected: p.clone(),
        format,
        mount: None,
    }
}

// ---- mounting ----

pub fn mount_one(r: &Reporter, source: SourceRow, part: DetectedPartition, write: bool, choices: MountChoices) {
    r.progress(0.0, Some(format!("Mounting {}...", part.name())));
    let key = source.key.clone();
    let part_id = part.id().to_string();
    let changes = choices.changes_path();
    let result = (|| -> Result<(fx_mount::Mounted, String), String> {
        let device = open_with_changes(r, &source, write, changes.as_deref())?;
        let mut volume = scanner::open_partition(&device, &part, write).map_err(describe)?;
        volume.set_shorten_names(choices.cut_names);
        if write {
            let report = volume.check(false, |_| {}).map_err(describe)?;
            if report.errors() > 0 {
                return Err(format!(
                    "Refusing to mount {} read/write: fsck found {} structural error(s). Mount it read-only and copy your data off first.",
                    part.name(),
                    report.errors()
                ));
            }
        }
        volume.scan_free_space(|_| {}).map_err(describe)?;
        let label = volume
            .label()
            .map_err(describe)?
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| part.name().to_string());
        let mut usage = format!(
            "{} used of {}",
            size::format(volume.total_bytes() - volume.free_bytes()),
            size::format(volume.total_bytes())
        );
        if let Some(path) = &changes {
            usage += &format!(", changes go to {} and the drive isn't touched", path.display());
        }
        if choices.cut_names {
            usage += ", long names are shortened";
        }
        let folder = choices.mount_folder();
        let mounted =
            fx_mount::mount_with(volume, &label, folder.as_deref(), &choices.mount_options()).map_err(describe)?;
        Ok((mounted, usage))
    })();
    r.send(Msg::Mounted { key, part_id, result });
}

pub fn unmount(r: &Reporter, entries: Vec<(String, String, fx_mount::Mounted)>) {
    for (key, part_id, mounted) in entries {
        let point = mounted.mount_point().to_string();
        r.progress(0.0, Some(format!("Unmounting {point}...")));
        let result = mounted.unmount().map_err(describe);
        if result.is_ok() {
            r.send(Msg::Status(format!("Unmounted {point}")));
            r.log(format!("Unmounted {point}"));
        }
        r.send(Msg::Unmounted { key, part_id, result });
    }
}

// ---- the label ----

/// Reads the label the partition has now, for the window that changes it.
pub fn prepare_label(r: &Reporter, source: SourceRow, part: DetectedPartition, changes: Option<PathBuf>) {
    r.progress(0.0, Some(format!("Reading the label of {}...", part.name())));
    let result = (|| -> Result<LabelInfo, String> {
        // with try-out mode on but no changes file yet, the drive's own label is the current one
        let existing = changes.as_deref().filter(|p| p.exists());
        let device = open_with_changes(r, &source, false, existing)?;
        let mut volume = scanner::open_partition(&device, &part, false).map_err(describe)?;
        let current = volume.label().map_err(describe)?.filter(|l| !l.is_empty());
        Ok(LabelInfo {
            key: source.key.clone(),
            part_id: part.id().to_string(),
            part_name: part.name().to_string(),
            current,
            changes_file: changes.clone(),
            is_image_file: source.kind == SourceKind::Image,
        })
    })();
    match result {
        Ok(info) => {
            r.send(Msg::Status("Ready.".into()));
            r.send(Msg::OpenLabel(info));
        }
        Err(err) => r.send(Msg::Error(err)),
    }
}

/// Writes the new label, into the changes file when there is one and into the drive otherwise.
/// An empty label removes it.
pub fn set_label(r: &Reporter, source: SourceRow, part: DetectedPartition, label: String, changes: Option<PathBuf>) {
    r.progress(0.0, Some(format!("Changing the label of {}...", part.name())));
    let result = (|| -> Result<(), String> {
        let device = open_with_changes(r, &source, true, changes.as_deref())?;
        let mut volume = scanner::open_partition(&device, &part, true).map_err(describe)?;
        let report = volume.check(false, |_| {}).map_err(describe)?;
        if report.errors() > 0 {
            return Err(format!(
                "Refusing to change the label of {}: fsck found {} structural error(s).",
                part.name(),
                report.errors()
            ));
        }
        volume.set_label(&label).map_err(describe)?;
        volume.flush().map_err(describe)?;
        drop(volume);
        device.flush().map_err(describe)
    })();
    match result {
        Ok(()) => {
            let words = if label.is_empty() {
                format!("Removed the label of {}.", part.name())
            } else {
                format!("The label of {} is now \"{label}\".", part.name())
            };
            let words = match &changes {
                Some(path) => format!("{words} It was kept in {}, the drive isn't touched.", path.display()),
                None => words,
            };
            r.send(Msg::Status(words.clone()));
            r.log(words);
        }
        Err(err) => r.send(Msg::Error(err)),
    }
}

// ---- checking and formatting ----

pub fn check(r: &Reporter, source: SourceRow, part: DetectedPartition, changes: Option<PathBuf>) {
    r.progress(0.0, Some(format!("Checking {}...", part.name())));
    // in try-out mode, what is checked includes the changes made so far, if there are any
    let changes = changes.filter(|p| p.exists());
    // a mounted volume is being modified through its own copy of the directory tree, so check it read-only
    let result = (|| -> Result<String, String> {
        let device = open_with_changes(r, &source, false, changes.as_deref())?;
        let mut volume = scanner::open_partition(&device, &part, false).map_err(describe)?;
        let report = volume.check(false, |_| {}).map_err(describe)?;
        let mut text = report.to_text(part.name());
        if let Some(path) = &changes {
            text = format!("This includes the changes kept in {}.\n\n{text}", path.display());
        }
        Ok(text)
    })();
    match result {
        Ok(text) => {
            r.send(Msg::Text {
                title: format!("Check of {}", part.name()),
                text,
            });
            r.send(Msg::Status(format!("Checked {}.", part.name())));
            r.log(format!("Checked {}.", part.name()));
        }
        Err(err) => r.send(Msg::Error(err)),
    }
}

pub fn format(r: &Reporter, source: SourceRow, request: FormatRequest) {
    r.progress(0.0, Some(format!("Formatting {}...", source.title)));
    let _awake = KeepAwake::new("Formatting a drive");
    let result = (|| -> Result<(), String> {
        let device = open(&source, true)?;
        let progress = |p: f64| r.progress(p, None);
        if request.whole_image {
            let length = device.len() / 512 * 512;
            let options = FormatOptions {
                sectors_per_cluster: request.content_sectors_per_cluster,
                label: request.label.clone(),
                ..FormatOptions::default()
            };
            fatx::format(&device, 0, length, &options, progress).map_err(describe)?;
        } else {
            let options = HddFormatOptions {
                content_sectors_per_cluster: request.content_sectors_per_cluster,
                content_length: request.content_length,
                content_label: request.label.clone(),
                compat_flavor: request.compat_flavor,
            };
            formatter::format(&device, &request.partition_ids, &options, |_, p| progress(p)).map_err(describe)?;
        }
        device.flush().map_err(describe)
    })();
    match result {
        Ok(()) => {
            r.log(format!("Formatted {}.", source.title));
            r.send(Msg::Reload(source.key));
        }
        Err(err) => r.send(Msg::Error(err)),
    }
}

// ---- backups ----

pub fn backup(r: &Reporter, source: SourceRow, disk: DiskInfo, request: BackupRequest) {
    r.progress(0.0, Some(format!("Backing up {}...", source.title)));
    let _awake = KeepAwake::new("Backing up a drive");
    let result = (|| -> Result<backup::BackupResult, Error> {
        let device = fx_platform::open_disk(&disk, false)?;
        backup::create(
            device.as_ref(),
            &request.path,
            &BackupOptions {
                verify: request.verify,
                sparse: true,
                tolerate_read_errors: request.tolerate_read_errors,
                ..BackupOptions::default()
            },
            &mut r.copy_progress(),
            &r.cancel,
        )
    })();
    match result {
        Ok(done) => {
            r.send(Msg::Status(format!("Backup of {} is done.", source.title)));
            r.log(format!("Backed up {} to {}.", disk.display(), done.path.display()));
            if done.verified && !done.read_back_uncached {
                r.log(CACHE_NOTE);
            }
            if done.unreadable_ranges > 0 {
                r.log(format!(
                    "{} of the drive couldn't be read ({} place{}) and was saved as zeros.",
                    size::format(done.unreadable_bytes),
                    done.unreadable_ranges,
                    if done.unreadable_ranges == 1 { "" } else { "s" }
                ));
            }
            r.send(Msg::Text {
                title: "Backup finished".into(),
                text: backup_summary(&disk, &done),
            });
        }
        Err(Error::Cancelled) => {
            r.send(Msg::Status("Backup stopped.".into()));
            r.log(format!(
                "Backup of {} stopped, the partly written file was deleted.",
                source.title
            ));
        }
        Err(err) => r.send(Msg::Error(err.to_string())),
    }
}

fn backup_summary(disk: &DiskInfo, result: &backup::BackupResult) -> String {
    let sums = backup::checksum_path(&result.path);
    let sums_name = sums
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let unreadable = if result.unreadable_ranges > 0 {
        let report = backup::bad_sectors_path(&result.path);
        let report_name = report
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        format!(
            "\nIncomplete: {} of the drive ({} place{}) couldn't be read and was saved as zeros. {report_name} beside the backup lists where. Restore asks you to confirm before it writes an incomplete backup to a drive.\n",
            size::format(result.unreadable_bytes),
            result.unreadable_ranges,
            if result.unreadable_ranges == 1 { "" } else { "s" }
        )
    } else {
        String::new()
    };
    format!(
        "{}\n\nDrive: {}\nSize: {}, taking {} on disk (the empty parts of the drive aren't stored)\n{}\nSHA-256: {}\n{unreadable}\nA small file called {sums_name} was saved beside it. Keep the two together: Restore uses it to spot a damaged backup before anything is written to a drive.\n",
        result.path.display(),
        disk.display(),
        size::format(result.length),
        size::format(result.size_on_disk),
        if result.verified {
            "Checked: the file was read back and matches the drive."
        } else {
            "Checked: no, the file wasn't read back."
        },
        result.sha256
    )
}

/// Reads what the restore window needs to know about the drives it could write to.
pub fn prepare_restore(r: &Reporter, backup: Option<PathBuf>, in_use: std::collections::HashSet<String>) {
    r.progress(0.0, Some("Looking at the drives...".into()));
    let disks = fx_platform::list_disks();
    let mut sectors: HashMap<String, SecuritySector> = HashMap::new();
    // A drive that won't be read just has no answer.
    for disk in disks.iter().filter(|d| !d.is_system && !d.has_volumes) {
        if let Ok(device) = fx_platform::open_disk(disk, false)
            && let Ok(Some(sector)) = security::read(device.as_ref())
        {
            sectors.insert(disk.id.clone(), sector);
        }
    }
    r.send(Msg::Status("Ready.".into()));
    r.send(Msg::OpenRestore(RestoreInfo {
        disks,
        backup,
        in_use,
        sectors,
    }));
}

pub fn restore(r: &Reporter, request: RestoreRequest, loaded_key: Option<String>) {
    let _ = loaded_key;
    r.progress(0.0, Some(format!("Restoring to {}...", request.target.display())));
    let _awake = KeepAwake::new("Restoring a backup to a drive");
    let wrote = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&wrote);
    let result = (|| -> Result<backup::RestoreResult, String> {
        // the drive in the slot could have changed since the window looked at it
        safety::check_write(&request.target, false)?;
        let target = fx_platform::open_disk(&request.target, true).map_err(describe)?;
        if request.keep_header {
            let image = FileDevice::open(&request.backup, false).map_err(describe)?;
            if let Some(problem) = security::keep_problem_for(&image, target.as_ref()).map_err(describe)? {
                return Err(problem);
            }
        }
        let options = RestoreOptions {
            verify: request.verify,
            skip_first_bytes: if request.keep_header {
                security::HEADER_LENGTH
            } else {
                0
            },
            allow_incomplete: request.allow_incomplete,
            writing_started: Some(Box::new(move || flag.store(true, Ordering::Relaxed))),
        };
        backup::restore(
            &request.backup,
            target.as_ref(),
            options,
            &mut r.copy_progress(),
            &r.cancel,
        )
        .map_err(|e| match e {
            Error::Cancelled => "\u{0}cancelled".to_string(),
            other => other.to_string(),
        })
    })();

    let target = request.target.display();
    match result {
        Ok(done) => {
            r.send(Msg::Status(format!("{target} now matches the backup.")));
            let name = request
                .backup
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            r.log(format!(
                "Restored {name} to {target}{}{}",
                if done.skipped > 0 {
                    ", keeping the drive's own security sector"
                } else {
                    ""
                },
                if done.verified { ", read back and checked." } else { "." }
            ));
            if done.verified && !done.read_back_uncached {
                r.log(CACHE_NOTE);
            }
            if !done.checksum_file_used {
                r.log("There was no checksum file beside the backup, so the backup itself couldn't be checked for damage.");
            }
        }
        Err(text) if text == "\u{0}cancelled" => {
            r.send(Msg::Status("Restore stopped.".into()));
            if wrote.load(Ordering::Relaxed) {
                r.log(format!(
                    "Restore to {target} stopped part way. The drive holds a partial copy."
                ));
                r.send(Msg::Text {
                    title: "Restore stopped".into(),
                    text: "The drive was only partly written, so it won't work yet. Restore the backup to it again to finish the job.".into(),
                });
            } else {
                r.log(format!("Restore to {target} stopped before anything was written."));
            }
        }
        Err(text) => {
            if wrote.load(Ordering::Relaxed) {
                r.log(format!(
                    "{target} may hold a partial copy now, restore the backup to it again."
                ));
            }
            r.send(Msg::Error(text));
        }
    }
    // whatever happened, what the list knows about that drive is out of date now
    r.send(Msg::Reload("*".into()));
}

// ---- the driver ----

pub fn install_driver(r: &Reporter) {
    r.progress(0.0, Some("Installing the driver...".into()));
    let result = fx_platform::install_driver_package();
    match result {
        Ok(()) => {
            let installed = fx_mount::driver_installed();
            r.send(Msg::DriverInstalled {
                restart_needed: !installed,
            });
        }
        Err(err) => r.send(Msg::Error(err)),
    }
}

/// A short report of what a check found, in plain words.
pub trait ReportText {
    fn to_text(&self, name: &str) -> String;
}

impl ReportText for fx_core::fatx::FsckReport {
    fn to_text(&self, name: &str) -> String {
        let mut text = format!(
            "{name}: {} folders, {} files, {} of data.\n\n",
            self.directories,
            self.files,
            size::format(self.file_bytes)
        );
        if self.issues.is_empty() {
            text += "No problems found.\n";
        } else {
            for issue in &self.issues {
                let severity = match issue.severity {
                    fx_core::fatx::Severity::Info => "Info",
                    fx_core::fatx::Severity::Warning => "Warning",
                    fx_core::fatx::Severity::Error => "Error",
                };
                text += &format!("{severity}: {}\n", issue.message);
            }
            text += "\n";
            text += if self.errors() > 0 {
                "There is real damage. Copy your files somewhere safe before changing anything.\n"
            } else {
                "Nothing is lost, there is just some unused space that the command line tool can recover or release (fsck --fix).\n"
            };
        }
        text
    }
}

/// Said when a check couldn't be made to read from the drive itself.
const CACHE_NOTE: &str = "This system can't be told to forget what it remembers of the drive, so the read back may have come from memory and not from the drive itself.";

// ---- the changes kept in try-out mode ----

/// How a command of the command line tool ended, and what it said.
#[derive(Debug)]
pub struct CliResult {
    pub code: i32,
    pub out: String,
    pub err: String,
}

impl CliResult {
    /// What to tell the person when it didn't work, without the program's name in front.
    pub fn failure_text(&self) -> String {
        let err = self
            .err
            .lines()
            .map(|l| l.trim().trim_start_matches("freexplorer-rs: "))
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if !err.is_empty() {
            return err;
        }
        // a question that wasn't answered yes says so on the other stream
        match self.out.lines().rev().map(str::trim).find(|l| !l.is_empty()) {
            Some(last) => last.to_string(),
            None => format!("That didn't work (code {}).", self.code),
        }
    }
}

/// Hands on what is written to it a line at a time, and keeps all of it.
struct LineCollector<'a> {
    text: String,
    pending: Vec<u8>,
    on_line: Option<&'a mut dyn FnMut(&str)>,
}

impl<'a> LineCollector<'a> {
    fn new(on_line: Option<&'a mut dyn FnMut(&str)>) -> Self {
        LineCollector {
            text: String::new(),
            pending: Vec::new(),
            on_line,
        }
    }

    fn line(&mut self, bytes: &[u8]) {
        let line = String::from_utf8_lossy(bytes);
        let line = line.trim_end_matches(['\r', '\n']);
        self.text.push_str(line);
        self.text.push('\n');
        if let Some(on_line) = &mut self.on_line {
            on_line(line);
        }
    }

    /// Everything that was written, with a last line that never got its newline included.
    fn finish(mut self) -> String {
        if !self.pending.is_empty() {
            let rest = std::mem::take(&mut self.pending);
            self.line(&rest);
        }
        self.text
    }
}

impl Write for LineCollector<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.pending.extend_from_slice(buf);
        while let Some(end) = self.pending.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=end).collect();
            self.line(&line);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Runs a command of the command line tool in this worker, as if it had been typed. It can't ask
/// anything: whatever needs an answer has to be given in the arguments.
pub fn run_cli(args: &[String], cancel: &Cancel, on_line: &mut dyn FnMut(&str)) -> CliResult {
    let mut out = LineCollector::new(Some(on_line));
    let mut err = LineCollector::new(None);
    let mut input = io::empty();
    let code = {
        let mut ctx = freexplorer_rs::Context {
            out: &mut out,
            err: &mut err,
            input: &mut input,
            cancel: cancel.clone(),
        };
        freexplorer_rs::run(args, &mut ctx)
    };
    CliResult {
        code,
        out: out.finish(),
        err: err.finish(),
    }
}

/// "  40%  1.2 GB of 3 GB", the way the command line tool reports a copy as it goes.
fn progress_line(line: &str) -> Option<(f64, &str)> {
    let (percent, rest) = line.trim_start().split_once('%')?;
    let percent: f64 = percent.trim().parse().ok()?;
    Some(((percent / 100.0).clamp(0.0, 1.0), rest.trim()))
}

/// Passes what a command says on to the window: a copy as the progress bar, the rest as the status
/// line and, when `log` is set, in the log as well.
fn say_on(r: &Reporter, log: bool) -> impl FnMut(&str) + use<> {
    let r = r.clone();
    move |line: &str| {
        if let Some((fraction, rest)) = progress_line(line) {
            r.progress(fraction, Some(rest.to_string()));
        } else if !line.trim().is_empty() {
            r.send(Msg::Status(line.trim().to_string()));
            if log {
                r.log(line.trim());
            }
        }
    }
}

/// Shows what the changes kept in try-out mode would do to the drive. Nothing is changed.
pub fn review_changes(r: &Reporter, form: ChangesForm) {
    r.progress(0.0, Some(format!("Comparing {} with the drive...", form.file_name())));
    let result = run_cli(&form.review_args(), &r.cancel, &mut say_on(r, false));
    if result.code == 0 {
        r.send(Msg::Status(format!(
            "Looked through the changes in {}.",
            form.file_name()
        )));
        r.send(Msg::Text {
            title: format!("Changes kept in {}", form.file_name()),
            text: format!(
                "{} isn't changed by these. + was added, ~ was changed, - was removed.\n\n{}",
                form.target_text(),
                result.out
            ),
        });
    } else if result.code == 130 {
        r.send(Msg::Status(
            "Stopped looking through the changes. Nothing was changed.".into(),
        ));
    } else {
        r.send(Msg::Error(result.failure_text()));
    }
}

/// Makes a verified backup of the drive, writes the changes to it and checks it. The command line
/// tool's `diff apply` does all of that, and refuses a changes file that doesn't fit the drive.
pub fn apply_changes(r: &Reporter, form: ChangesForm) {
    let Some(args) = form.apply_args() else {
        r.send(Msg::Error(
            "Something is missing before the changes can be applied.".into(),
        ));
        return;
    };
    r.progress(
        0.0,
        Some(format!("Applying {} to {}...", form.file_name(), form.target_text())),
    );
    let _awake = KeepAwake::new("Applying changes to a drive");
    let result = run_cli(&args, &r.cancel, &mut say_on(r, true));
    match result.code {
        0 => {
            r.send(Msg::Status(format!("Applied {}.", form.file_name())));
            r.log(format!("Applied {} to {}.", form.file_name(), form.target_text()));
            r.send(Msg::Text {
                title: "Changes applied".into(),
                text: format!(
                    "{}\n\nThe changes file was kept. Discard it when you no longer want it.\n",
                    result.out.trim_end()
                ),
            });
        }
        // stopped while the backup was being made, which is before anything is written
        130 => {
            r.send(Msg::Status("Stopped. The drive was not written to.".into()));
            r.log("Applying the changes was stopped before anything was written to the drive.");
        }
        _ => r.send(Msg::Error(result.failure_text())),
    }
    // whatever happened, what is on the drive is worth looking at again
    r.send(Msg::Reload(form.key.clone()));
}

/// Deletes the changes file. The drive was never touched, so there is nothing else to undo.
pub fn discard_changes(r: &Reporter, form: ChangesForm) {
    r.progress(0.0, Some(format!("Discarding {}...", form.file_name())));
    let result = run_cli(&form.discard_args(), &r.cancel, &mut say_on(r, false));
    if result.code == 0 {
        r.send(Msg::Status(format!("Discarded {}.", form.file_name())));
        r.log(format!("Discarded the changes in {}.", form.file.display()));
    } else {
        r.send(Msg::Error(result.failure_text()));
    }
}

pub fn mark_mounted(partitions: &mut [PartRow], part_id: &str, point: &str, read_only: bool) {
    if let Some(row) = partitions.iter_mut().find(|p| p.id() == part_id) {
        row.mount = Some(MountState {
            point: point.to_string(),
            read_only,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ChangesStep;

    fn cli(args: &[&str]) -> CliResult {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        run_cli(&args, &Cancel::new(), &mut |_| {})
    }

    fn s(path: &Path) -> &str {
        path.to_str().unwrap()
    }

    fn reporter() -> Reporter {
        let (tx, _rx) = std::sync::mpsc::channel();
        Reporter::new(tx, eframe::egui::Context::default(), Cancel::new())
    }

    /// A USB drive opens, is scanned and takes changes in a file like the other kinds of source,
    /// and the files of the stick aren't touched by it.
    #[test]
    fn a_usb_drive_opens_scans_and_keeps_its_changes_in_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let stick = crate::model::fixtures::usb_stick(dir.path());
        let source = SourceRow::from_usb(&stick).unwrap();
        let device = open(&source, false).unwrap();
        let scan = scanner::scan(device.as_ref()).unwrap();
        assert_eq!(scan.kind, DriveKind::UsbDrive);
        assert!(scan.partitions.iter().any(|p| p.id() == "content" && p.can_mount()));
        assert_eq!(device.len(), 580 << 20);

        // written through a changes file, the files of the stick stay as they were
        let changes = dir.path().join("try.fxdiff");
        let at = 0x2000_0000u64 + 0x40_0000;
        let before = {
            let mut bytes = [0u8; 16];
            device.read_at(at, &mut bytes).unwrap();
            bytes
        };
        assert_eq!(before, [0u8; 16]);
        {
            let tryout = open_with_changes(&reporter(), &source, true, Some(&changes)).unwrap();
            tryout.write_at(at, b"written to try out").unwrap();
            tryout.flush().unwrap();
        }
        assert!(changes.exists());
        let mut plain = [0u8; 16];
        open(&source, false).unwrap().read_at(at, &mut plain).unwrap();
        assert_eq!(plain, [0u8; 16], "the stick's own files changed");
        let mut seen = [0u8; 16];
        open_with_changes(&reporter(), &source, false, Some(&changes))
            .unwrap()
            .read_at(at, &mut seen)
            .unwrap();
        assert_eq!(&seen, b"written to try o");
    }

    #[test]
    fn what_the_command_line_tool_prints_comes_back_a_line_at_a_time() {
        let mut lines = Vec::new();
        let result = run_cli(&["version".to_string()], &Cancel::new(), &mut |l| {
            lines.push(l.to_string())
        });
        assert_eq!(result.code, 0);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].starts_with("freeXplorer-rs "), "{lines:?}");
        assert_eq!(result.out, format!("{}\n", lines[0]));
    }

    #[test]
    fn a_line_that_never_got_its_newline_is_not_lost() {
        let mut seen = Vec::new();
        let mut on_line = |l: &str| seen.push(l.to_string());
        let mut collector = LineCollector::new(Some(&mut on_line));
        collector.write_all(b"first\r\nsec").unwrap();
        collector.write_all(b"ond\nthird").unwrap();
        let text = collector.finish();
        assert_eq!(text, "first\nsecond\nthird\n");
        assert_eq!(seen, ["first", "second", "third"]);
    }

    #[test]
    fn a_failure_is_told_without_the_programs_name() {
        let result = cli(&["nonsense"]);
        assert_eq!(result.code, 2);
        let text = result.failure_text();
        assert!(text.contains("unknown command"), "{text}");
        assert!(!text.starts_with("freexplorer-rs"), "{text}");

        // an unanswered question says so on the other stream
        let declined = CliResult {
            code: 1,
            out: "Type yes:\nNot confirmed; nothing was changed.\n".into(),
            err: String::new(),
        };
        assert_eq!(declined.failure_text(), "Not confirmed; nothing was changed.");
        let silent = CliResult {
            code: 7,
            out: String::new(),
            err: String::new(),
        };
        assert!(silent.failure_text().contains("code 7"));
    }

    #[test]
    fn copy_progress_is_told_from_other_lines() {
        assert_eq!(progress_line("   40%  1.2 GB of 3 GB"), Some((0.4, "1.2 GB of 3 GB")));
        assert_eq!(progress_line("100%  done"), Some((1.0, "done")));
        assert_eq!(progress_line("Copying the drive..."), None);
        assert_eq!(progress_line("Changes: 12 blocks (100% sure)."), None);
    }

    /// The whole of try-out changes the way the window does it: the arguments the form builds go to
    /// the command line tool, which looks through the changes, applies them behind a backup and
    /// deletes the file.
    #[test]
    fn changes_can_be_reviewed_applied_and_discarded_from_the_form() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("drive.img");
        let r = cli(&[
            "new-image",
            s(&image),
            "--size",
            "64M",
            "--partition",
            "--label",
            "Test",
        ]);
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);

        // something changed in try-out mode: it goes to the changes file, not to the image
        let tree = dir.path().join("tree");
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::write(tree.join("hello.txt"), b"from try-out").unwrap();
        let changes = dir.path().join("try.fxdiff");
        let r = cli(&["put", s(&image), s(&tree), "\\Added", "--diff", s(&changes)]);
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
        let untouched = std::fs::read(&image).unwrap();

        let source = SourceRow::from_image(&image);
        let device = open(&source, false).unwrap();
        let scan = scanner::scan(device.as_ref()).unwrap();
        let part = describe_partition(&device, &scan.partitions[0]);
        let mut form = ChangesForm::new(&source, &part, changes.clone(), dir.path());
        assert_eq!(form.step, ChangesStep::Overview);

        // review: lists what changed and writes nothing
        let r = run_cli(&form.review_args(), &Cancel::new(), &mut |_| {});
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
        assert!(r.out.contains("Added"), "{}", r.out);
        assert_eq!(std::fs::read(&image).unwrap(), untouched);

        // apply: not until the backup place is fine and it was confirmed
        form.backup = dir.path().join("before.img").to_string_lossy().into_owned();
        form.refresh();
        assert!(form.backup_problem().is_none(), "{:?}", form.backup_problem());
        assert!(form.apply_args().is_none());
        form.understood = true;
        let args = form.apply_args().expect("confirmed, so it can go ahead");
        assert!(args.contains(&"--yes".to_string()));
        let r = run_cli(&args, &Cancel::new(), &mut |_| {});
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
        assert!(r.out.contains("Applied and checked successfully"), "{}", r.out);
        // the backup is the drive as it was, and the drive has the change now
        assert_eq!(std::fs::read(dir.path().join("before.img")).unwrap(), untouched);
        assert_ne!(std::fs::read(&image).unwrap(), untouched);
        let r = cli(&["ls", s(&image), "\\Added"]);
        assert!(r.out.contains("hello.txt"), "{}{}", r.out, r.err);

        // discard: the file goes, the drive keeps what was applied
        let r = run_cli(&form.discard_args(), &Cancel::new(), &mut |_| {});
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
        assert!(!changes.exists());
        let r = cli(&["ls", s(&image), "\\Added"]);
        assert!(r.out.contains("hello.txt"), "{}{}", r.out, r.err);
    }

    #[test]
    fn a_backup_place_that_is_taken_or_missing_stops_the_apply() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("drive.img");
        assert_eq!(cli(&["new-image", s(&image), "--size", "64M", "--partition"]).code, 0);
        let source = SourceRow::from_image(&image);
        let device = open(&source, false).unwrap();
        let scan = scanner::scan(device.as_ref()).unwrap();
        let part = describe_partition(&device, &scan.partitions[0]);
        let mut form = ChangesForm::new(&source, &part, dir.path().join("none.fxdiff"), dir.path());
        form.understood = true;

        form.backup = String::new();
        form.refresh();
        assert!(form.backup_problem().is_some());
        assert!(!form.can_apply());

        // a file that is already there is never written over
        form.backup = image.to_string_lossy().into_owned();
        form.refresh();
        assert!(form.backup_problem().is_some());
        assert!(!form.can_apply());

        form.backup = dir
            .path()
            .join("elsewhere")
            .join("x.img")
            .to_string_lossy()
            .into_owned();
        form.refresh();
        assert!(form.backup_problem().is_some(), "the folder doesn't exist");
    }
}
