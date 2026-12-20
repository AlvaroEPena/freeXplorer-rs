//! What the window knows and the rules it follows, with nothing about drawing in it so it can be
//! tested like any other code.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use fx_core::backup::{self, DestinationCheck};
use fx_core::device::{BlockDevice, FileDevice};
use fx_core::fatx::Flavor;
use fx_core::size;
use fx_core::xbox360::layout;
use fx_core::xbox360::scanner::{DetectedPartition, DriveKind, DriveScan};
use fx_core::xbox360::security::{self, SecuritySector};
use fx_platform::{DiskInfo, safety};

// ---- the lists ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Disk,
    Image,
    /// The files that a console keeps on a USB stick, which is the folder the stick is mounted in.
    Usb,
}

/// A physical disk, a backup file or a USB drive in the list on the left.
#[derive(Debug, Clone)]
pub struct SourceRow {
    pub key: String,
    pub kind: SourceKind,
    pub title: String,
    pub subtitle: String,
    pub note: Option<String>,
    pub disk: Option<DiskInfo>,
    pub image: Option<PathBuf>,
    /// The folder of a USB drive.
    pub usb: Option<PathBuf>,
    pub loaded: Option<Loaded>,
}

impl SourceRow {
    pub fn from_disk(disk: &DiskInfo) -> SourceRow {
        let model = if disk.model.trim().is_empty() {
            "Unknown drive"
        } else {
            disk.model.as_str()
        };
        SourceRow {
            key: format!("disk:{}", disk.id),
            kind: SourceKind::Disk,
            title: format!("Disk {}", disk.id),
            subtitle: format!(
                "{model}  ·  {}  ·  {}  ·  {}",
                size::format(disk.length),
                disk.bus,
                disk.sectors_text()
            ),
            note: if disk.is_system {
                Some("This computer is running from this disk".into())
            } else if disk.has_volumes {
                Some("Has file systems mounted, probably a PC disk".into())
            } else if disk.has_unusual_sectors() {
                Some(format!(
                    "Reports {}-byte sectors, a console drive normally shows 512. Probably the adapter's 4K mode",
                    disk.sector_size
                ))
            } else {
                None
            },
            disk: Some(disk.clone()),
            image: None,
            usb: None,
            loaded: None,
        }
    }

    /// The row for the folder a USB drive is mounted in. Opens its files to see that it is one.
    pub fn from_usb(path: &Path) -> Result<SourceRow, String> {
        let full = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let device = fx_core::usb::UsbDataDevice::open(&full, false).map_err(|e| {
            format!(
                "{} isn't the folder of a USB drive that a console set up: {e}",
                full.display()
            )
        })?;
        let files = device.file_lengths().len();
        Ok(SourceRow {
            // the path itself, like a backup file has: it is also what the command line tool is told,
            // and a path can't be a file and a folder at once
            key: full.to_string_lossy().into_owned(),
            kind: SourceKind::Usb,
            title: format!(
                "USB drive in {}",
                full.file_name()
                    .map_or_else(|| full.display().to_string(), |n| n.to_string_lossy().into_owned())
            ),
            subtitle: format!("USB drive  ·  {}  ·  {files} files", size::format(device.len())),
            note: Some("It can't be formatted here, only a console can".into()),
            disk: None,
            image: None,
            usb: Some(device.folder().to_path_buf()),
            loaded: None,
        })
    }

    pub fn from_image(path: &Path) -> SourceRow {
        let full = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let length = std::fs::metadata(&full).map(|m| m.len()).unwrap_or(0);
        SourceRow {
            key: full.to_string_lossy().into_owned(),
            kind: SourceKind::Image,
            title: full
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            subtitle: format!("Backup file  ·  {}", size::format(length)),
            note: None,
            disk: None,
            image: Some(full),
            usb: None,
            loaded: None,
        }
    }
}

/// What reading a source found.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub scan: DriveScan,
    pub partitions: Vec<PartRow>,
}

#[derive(Debug, Clone)]
pub struct MountState {
    pub point: String,
    pub read_only: bool,
}

#[derive(Debug, Clone)]
pub struct PartRow {
    pub detected: DetectedPartition,
    pub format: String,
    pub mount: Option<MountState>,
}

impl PartRow {
    pub fn id(&self) -> &str {
        self.detected.id()
    }

    pub fn name(&self) -> &str {
        self.detected.name()
    }

    pub fn offset_text(&self) -> String {
        format!("0x{:X}", self.detected.offset())
    }

    pub fn size_text(&self) -> String {
        size::format(self.detected.length())
    }

    pub fn can_mount(&self) -> bool {
        self.detected.can_mount()
    }

    pub fn is_mounted(&self) -> bool {
        self.mount.is_some()
    }

    pub fn status(&self) -> String {
        if let Some(m) = &self.mount {
            // a drive letter is short enough to show, a folder path isn't
            let place = if m.point.chars().count() <= 3 {
                format!("as {}", m.point)
            } else {
                "in a folder".to_string()
            };
            return format!(
                "Mounted {place} ({})",
                if m.read_only { "read-only" } else { "read/write" }
            );
        }
        if !self.detected.spec.is_fatx() {
            return "Cache, not browsable".into();
        }
        if !self.detected.has_signature {
            return "Not formatted".into();
        }
        "Ready to mount".into()
    }
}

pub fn drive_summary(title: &str, scan: &DriveScan, usable: usize) -> String {
    match scan.kind {
        DriveKind::Unknown => format!("{title}: no Xbox 360 partitions found. It may be blank, you can format it."),
        DriveKind::SinglePartition => format!("{title}: a single FATX partition."),
        DriveKind::MemoryUnit => format!(
            "{title}: Xbox 360 memory unit, {usable} partition{} you can open.",
            if usable == 1 { "" } else { "s" }
        ),
        DriveKind::UsbDrive => format!(
            "{title}: Xbox 360 USB drive, {usable} partition{} you can open.",
            if usable == 1 { "" } else { "s" }
        ),
        DriveKind::Devkit => format!(
            "{title}: Xbox 360 devkit drive, {usable} partition{} you can open.",
            if usable == 1 { "" } else { "s" }
        ),
        DriveKind::Xbox360Drive => format!(
            "{title}: Xbox 360 drive, {usable} partition{} you can open.",
            if usable == 1 { "" } else { "s" }
        ),
    }
}

// ---- format ----

#[derive(Debug, Clone)]
pub struct FormatInfo {
    pub title: String,
    pub disk: Option<DiskInfo>,
    pub layout_fits: bool,
    pub scan: DriveScan,
}

#[derive(Debug, Clone)]
pub struct PartitionChoice {
    pub id: String,
    pub name: String,
    pub description: String,
    pub length: u64,
    pub selected: bool,
}

impl PartitionChoice {
    pub fn size_text(&self) -> String {
        size::format(self.length)
    }
}

pub const CLUSTER_CHOICES: [(&str, u32); 4] = [
    ("Automatic (16 KB)", 0),
    ("16 KB", 0x20),
    ("32 KB", 0x40),
    ("64 KB", 0x80),
];

#[derive(Debug, Clone)]
pub struct FormatRequest {
    pub whole_image: bool,
    pub partition_ids: Vec<String>,
    pub content_sectors_per_cluster: u32,
    pub content_length: u64,
    pub label: Option<String>,
    pub compat_flavor: Flavor,
}

/// The format window. All the rules live here.
#[derive(Debug, Clone)]
pub struct FormatForm {
    pub info: FormatInfo,
    pub whole_image: bool,
    pub choices: Vec<PartitionChoice>,
    pub compat_is_formatted: bool,
    pub compat_only: bool,
    pub label: String,
    pub limit_content: bool,
    pub content_gigabytes: String,
    pub cluster: usize,
    pub compat_original_style: bool,
    pub confirm: String,
}

impl FormatForm {
    pub fn new(info: FormatInfo) -> FormatForm {
        let mut choices = Vec::new();
        let mut compat_is_formatted = false;
        if info.layout_fits {
            for spec in layout::partitions(info.scan.visible_length)
                .into_iter()
                .filter(|p| p.is_fatx())
            {
                if spec.length < 0x100_0000 {
                    continue;
                }
                let detected = info.scan.partitions.iter().find(|p| p.id() == spec.id);
                if spec.id == layout::COMPAT_ID {
                    compat_is_formatted = detected.is_some_and(|d| d.can_mount());
                }
                // Content and the compatibility partition are what a drive is formatted for. The two system
                // partitions are only ticked when they aren't there yet, an existing one is best left alone.
                let selected = spec.id == layout::CONTENT_ID
                    || spec.id == layout::COMPAT_ID
                    || detected.is_none_or(|d| !d.can_mount());
                choices.push(PartitionChoice {
                    id: spec.id.to_string(),
                    name: spec.name.to_string(),
                    description: spec.description.to_string(),
                    length: spec.length,
                    selected,
                });
            }
        }
        FormatForm {
            whole_image: !info.layout_fits,
            info,
            choices,
            compat_is_formatted,
            compat_only: false,
            label: String::new(),
            limit_content: false,
            content_gigabytes: String::new(),
            cluster: 0,
            compat_original_style: false,
            confirm: String::new(),
        }
    }

    pub fn show_modes(&self) -> bool {
        !self.whole_image
    }

    pub fn show_choices(&self) -> bool {
        !self.whole_image && !self.compat_only
    }

    pub fn show_content_options(&self) -> bool {
        !self.compat_only
    }

    pub fn show_advanced(&self) -> bool {
        !self.whole_image
    }

    pub fn compat_note(&self) -> &'static str {
        if !self.compat_only {
            ""
        } else if self.compat_is_formatted {
            "This drive has an Xbox 1 Compatibility partition. It will be erased and made again."
        } else {
            "This drive has no Xbox 1 Compatibility partition yet. It will be created."
        }
    }

    pub fn heading(&self) -> String {
        match &self.info.disk {
            Some(d) => format!("Format {}", d.display()),
            None => format!("Format {}", self.info.title),
        }
    }

    /// what has to be typed before the Format button is enabled
    pub fn confirmation_phrase(&self) -> String {
        match &self.info.disk {
            Some(d) => safety::confirmation_phrase(d),
            None => "format".into(),
        }
    }

    pub fn warning(&self) -> &'static str {
        if self.whole_image {
            "The whole image will be erased and turned into one empty FATX volume."
        } else if self.compat_only {
            "Only the Xbox 1 Compatibility partition is touched. Everything else on the drive stays as it is, and so does its security sector."
        } else {
            "Everything on the partitions you tick will be erased. Other partitions are left alone, and so is the drive's security sector."
        }
    }

    pub fn label_problem(&self) -> Option<&'static str> {
        (!self.compat_only && self.label.chars().count() > 15).then_some("A label can be 15 characters at most.")
    }

    fn gigabytes(&self) -> Option<u64> {
        let gb: f64 = self.content_gigabytes.trim().parse().ok()?;
        (gb.is_finite() && gb > 0.0).then(|| (gb * (1u64 << 30) as f64) as u64 / 512 * 512)
    }

    pub fn content_size_problem(&self) -> Option<String> {
        if self.compat_only || !self.limit_content || self.content_gigabytes.trim().is_empty() {
            return None;
        }
        let Some(bytes) = self.gigabytes() else {
            return Some("Type a number of gigabytes.".into());
        };
        if let Some(content) = self.choices.iter().find(|c| c.id == layout::CONTENT_ID)
            && bytes > content.length
        {
            return Some(format!("That's more than the {} available.", content.size_text()));
        }
        if bytes < 0x100_0000 {
            return Some("That's too small.".into());
        }
        None
    }

    pub fn can_format(&self) -> bool {
        self.confirm.trim().eq_ignore_ascii_case(&self.confirmation_phrase())
            && self.label_problem().is_none()
            && self.content_size_problem().is_none()
            && (self.whole_image || self.compat_only || self.choices.iter().any(|c| c.selected))
            && (self.compat_only || !self.limit_content || !self.content_gigabytes.trim().is_empty())
    }

    pub fn build_request(&self) -> Option<FormatRequest> {
        if !self.can_format() {
            return None;
        }
        let flavor = if self.compat_original_style {
            Flavor::Xbox
        } else {
            Flavor::Xbox360
        };
        if self.compat_only {
            return Some(FormatRequest {
                whole_image: false,
                partition_ids: vec![layout::COMPAT_ID.to_string()],
                content_sectors_per_cluster: 0,
                content_length: 0,
                label: None,
                compat_flavor: flavor,
            });
        }
        let content_length = if self.limit_content {
            self.gigabytes().unwrap_or(0)
        } else {
            0
        };
        let label = self.label.trim();
        Some(FormatRequest {
            whole_image: self.whole_image,
            partition_ids: self
                .choices
                .iter()
                .filter(|c| c.selected)
                .map(|c| c.id.clone())
                .collect(),
            content_sectors_per_cluster: CLUSTER_CHOICES[self.cluster].1,
            content_length,
            label: (!label.is_empty()).then(|| label.to_string()),
            compat_flavor: flavor,
        })
    }
}

// ---- backup ----

#[derive(Debug, Clone)]
pub struct BackupRequest {
    pub path: PathBuf,
    pub verify: bool,
    /// Go on past sectors that can't be read, writing zeros there, and say where they were.
    pub tolerate_read_errors: bool,
}

#[derive(Debug, Clone)]
pub struct BackupForm {
    pub disk: DiskInfo,
    pub path: String,
    pub verify: bool,
    pub tolerate_read_errors: bool,
    checked: String,
    check: DestinationCheck,
}

impl BackupForm {
    pub fn new(disk: DiskInfo, start_folder: &Path, suggested_name: &str) -> BackupForm {
        let path = start_folder.join(suggested_name).to_string_lossy().into_owned();
        let check = check_destination(&path, disk.length);
        BackupForm {
            disk,
            checked: path.clone(),
            path,
            verify: true,
            tolerate_read_errors: false,
            check,
        }
    }

    /// Looks at the place again when the text was edited. Cheap, so it can be called every frame.
    pub fn refresh(&mut self) {
        if self.checked != self.path {
            self.checked = self.path.clone();
            self.check = check_destination(&self.path, self.disk.length);
        }
    }

    pub fn heading(&self) -> String {
        format!("Back up {}", self.disk.display())
    }

    pub fn problem(&self) -> Option<&str> {
        if self.path.trim().is_empty() {
            Some("Say where to save it.")
        } else {
            self.check.problem.as_deref()
        }
    }

    pub fn warning(&self) -> Option<&str> {
        self.check.warning.as_deref()
    }

    pub fn space_text(&self) -> String {
        if self.check.free_bytes > 0 {
            format!("{} free there.", size::format(self.check.free_bytes))
        } else {
            String::new()
        }
    }

    pub fn size_text(&self) -> String {
        format!(
            "The drive is {}. {}",
            size::format(self.disk.length),
            if self.check.sparse {
                "Empty parts of it aren't stored, so the file takes less room than that."
            } else {
                "The file takes all of that, this disk can't leave out the empty parts."
            }
        )
    }

    pub fn can_create(&self) -> bool {
        self.problem().is_none()
    }

    pub fn build_request(&self) -> Option<BackupRequest> {
        self.can_create().then(|| BackupRequest {
            path: std::path::absolute(&self.path).unwrap_or_else(|_| PathBuf::from(&self.path)),
            verify: self.verify,
            tolerate_read_errors: self.tolerate_read_errors,
        })
    }
}

pub fn check_destination(path: &str, length: u64) -> DestinationCheck {
    if path.trim().is_empty() {
        return DestinationCheck {
            problem: Some("Say where to save it.".into()),
            warning: None,
            free_bytes: 0,
            sparse: false,
        };
    }
    backup::check_destination(Path::new(path), length, fx_platform::destination_info)
}

pub fn suggested_backup_name(disk: &DiskInfo) -> String {
    let size_text = size::format(disk.length).replace(' ', "");
    format!(
        "Xbox 360 drive {size_text} {}.img",
        jiff::ZonedDateTime::now().strftime("%Y-%m-%d")
    )
}

// ---- the changes kept in try-out mode ----

/// Where the window is in dealing with a changes file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangesStep {
    /// what can be done with it
    Overview,
    /// the backup and the questions before writing it to the drive
    Apply,
    /// sure about deleting it
    Discard,
}

/// What the window for the changes kept in try-out mode knows. Reviewing, applying and
/// discarding are done by the command line tool's `diff` commands, so the two always agree.
#[derive(Debug, Clone)]
pub struct ChangesForm {
    pub key: String,
    /// what the command line tool is told the drive is: `disk:sdb`, or the path of the backup file
    pub spec: String,
    pub part_id: String,
    pub title: String,
    pub disk: Option<DiskInfo>,
    /// the drive, or the backup file when that is what the changes belong to
    pub length: u64,
    pub file: PathBuf,
    pub file_bytes: u64,
    pub step: ChangesStep,
    /// where the backup made before anything is written goes
    pub backup: String,
    /// typed to confirm, for a real drive
    pub typed: String,
    /// ticked to confirm, for a backup file
    pub understood: bool,
    checked: String,
    check: DestinationCheck,
}

impl ChangesForm {
    pub fn new(source: &SourceRow, part: &PartRow, file: PathBuf, start_folder: &Path) -> ChangesForm {
        let length = match (&source.disk, &source.image, &source.usb) {
            (Some(disk), _, _) => disk.length,
            (None, Some(image), _) => std::fs::metadata(image).map(|m| m.len()).unwrap_or(0),
            (None, None, Some(usb)) => fx_core::usb::UsbDataDevice::open(usb, false)
                .map(|d| d.len())
                .unwrap_or(0),
            (None, None, None) => 0,
        };
        let name = format!(
            "Before applying changes {}.img",
            jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H%M%S")
        );
        let backup = start_folder.join(name).to_string_lossy().into_owned();
        let check = check_destination(&backup, length);
        ChangesForm {
            key: source.key.clone(),
            spec: source.key.clone(),
            part_id: part.id().to_string(),
            title: source.title.clone(),
            disk: source.disk.clone(),
            length,
            file_bytes: std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0),
            file,
            step: ChangesStep::Overview,
            checked: backup.clone(),
            backup,
            typed: String::new(),
            understood: false,
            check,
        }
    }

    pub fn file_name(&self) -> String {
        self.file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.file.display().to_string())
    }

    /// What the changes are to, in a few words.
    pub fn target_text(&self) -> String {
        match &self.disk {
            Some(disk) => disk.display(),
            None => self.title.clone(),
        }
    }

    /// Looks at the backup's place again when the text was edited. Cheap, so it can run every frame.
    pub fn refresh(&mut self) {
        if self.checked != self.backup {
            self.checked = self.backup.clone();
            self.check = check_destination(&self.backup, self.length);
        }
    }

    pub fn backup_problem(&self) -> Option<&str> {
        if self.backup.trim().is_empty() {
            Some("Say where to save the backup.")
        } else {
            self.check.problem.as_deref()
        }
    }

    pub fn backup_warning(&self) -> Option<&str> {
        self.check.warning.as_deref()
    }

    pub fn backup_space_text(&self) -> String {
        let room = if self.check.free_bytes > 0 {
            format!(" {} free there.", size::format(self.check.free_bytes))
        } else {
            String::new()
        };
        format!(
            "The backup is a copy of all {}.{room}{}",
            size::format(self.length),
            if self.check.sparse {
                " Empty parts of it aren't stored."
            } else {
                ""
            }
        )
    }

    pub fn confirmation_phrase(&self) -> String {
        match &self.disk {
            Some(disk) => safety::confirmation_phrase(disk),
            None => String::new(),
        }
    }

    /// Whether what was typed or ticked is enough for a drive, or a backup file, to be written to.
    pub fn confirmed(&self) -> bool {
        match &self.disk {
            Some(disk) => safety::is_confirmed(disk, Some(&self.typed)),
            None => self.understood,
        }
    }

    pub fn can_apply(&self) -> bool {
        self.backup_problem().is_none() && self.confirmed()
    }

    /// The words after `diff apply` on the command line, or None while something is missing.
    pub fn apply_args(&self) -> Option<Vec<String>> {
        if !self.can_apply() {
            return None;
        }
        let backup = std::path::absolute(self.backup.trim()).unwrap_or_else(|_| PathBuf::from(self.backup.trim()));
        let mut args = vec![
            "diff".to_string(),
            "apply".into(),
            self.spec.clone(),
            self.file.to_string_lossy().into_owned(),
            backup.to_string_lossy().into_owned(),
        ];
        match &self.disk {
            Some(_) => args.extend(["--confirm".to_string(), self.typed.clone()]),
            None => args.push("--yes".into()),
        }
        Some(args)
    }

    /// The words after `diff list` on the command line.
    pub fn review_args(&self) -> Vec<String> {
        vec![
            "diff".to_string(),
            "list".into(),
            self.spec.clone(),
            self.part_id.clone(),
            "--diff".into(),
            self.file.to_string_lossy().into_owned(),
        ]
    }

    /// The words after `diff discard` on the command line.
    pub fn discard_args(&self) -> Vec<String> {
        vec![
            "diff".to_string(),
            "discard".into(),
            self.file.to_string_lossy().into_owned(),
            "--yes".into(),
        ]
    }
}

// ---- restore ----

#[derive(Debug, Clone)]
pub struct RestoreInfo {
    pub disks: Vec<DiskInfo>,
    pub backup: Option<PathBuf>,
    /// keys of the drives that have something mounted from them
    pub in_use: HashSet<String>,
    pub sectors: HashMap<String, SecuritySector>,
}

#[derive(Debug, Clone)]
pub struct RestoreTarget {
    pub disk: DiskInfo,
    pub problem: Option<String>,
}

impl RestoreTarget {
    pub fn enabled(&self) -> bool {
        self.problem.is_none()
    }
}

#[derive(Debug, Clone)]
pub struct RestoreRequest {
    pub backup: PathBuf,
    pub target: DiskInfo,
    pub verify: bool,
    pub keep_header: bool,
    /// The backup is marked incomplete (parts of it are zeros because they couldn't be read) and
    /// the person said to restore it all the same.
    pub allow_incomplete: bool,
}

/// The window that asks which backup goes onto which drive. The disk can't be picked by accident:
/// the risky ones are greyed out, and the name has to be typed before the button works.
#[derive(Debug, Clone)]
pub struct RestoreForm {
    info: RestoreInfo,
    pub backup_path: String,
    looked_at: String,
    backup_length: u64,
    backup_visible: u64,
    backup_problem: Option<String>,
    /// The backup has a report of unreadable parts beside it: some of it is zeros.
    backup_incomplete: bool,
    /// Ticked to restore a backup that is incomplete.
    pub allow_incomplete: bool,
    pub verify: bool,
    keep_header: bool,
    pub targets: Vec<RestoreTarget>,
    pub selected: Option<usize>,
    pub confirm: String,
}

impl RestoreForm {
    pub fn new(info: RestoreInfo) -> RestoreForm {
        let path = info
            .backup
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut form = RestoreForm {
            info,
            backup_path: path,
            looked_at: String::from("\u{0}"),
            backup_length: 0,
            backup_visible: 0,
            backup_problem: None,
            backup_incomplete: false,
            allow_incomplete: false,
            verify: true,
            keep_header: false,
            targets: Vec::new(),
            selected: None,
            confirm: String::new(),
        };
        form.refresh();
        form
    }

    /// Looks at the backup again when its path was edited.
    pub fn refresh(&mut self) {
        if self.looked_at == self.backup_path {
            return;
        }
        self.looked_at = self.backup_path.clone();
        self.look_at_backup();
    }

    fn look_at_backup(&mut self) {
        self.backup_length = 0;
        self.backup_visible = 0;
        self.backup_problem = None;
        self.backup_incomplete = false;
        // another backup, another answer
        self.allow_incomplete = false;
        let path = self.backup_path.trim();
        if path.is_empty() {
            self.backup_problem = Some("Pick the backup file.".into());
        } else if !Path::new(path).is_file() {
            self.backup_problem = Some("That file doesn't exist.".into());
        } else {
            self.backup_length = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            if self.backup_length == 0 {
                self.backup_problem = Some("That file is empty.".into());
            } else {
                self.backup_visible = visible_length_of(path);
                self.backup_incomplete = backup::is_incomplete_backup(Path::new(path));
            }
        }

        // the drives that can be used come first, the greyed out ones are only there so nobody wonders where a disk went
        let keep = self.selected.map(|i| self.targets[i].disk.id.clone());
        let mut targets: Vec<RestoreTarget> = self
            .info
            .disks
            .iter()
            .map(|d| RestoreTarget {
                disk: d.clone(),
                problem: self.problem_with(d),
            })
            .collect();
        targets.sort_by_key(|t| {
            (
                !t.enabled(),
                t.disk.id.parse::<u64>().unwrap_or(u64::MAX),
                t.disk.id.clone(),
            )
        });
        self.targets = targets;
        // keep the pick if it's still a good one
        self.selected = keep.and_then(|id| self.targets.iter().position(|t| t.disk.id == id && t.enabled()));
        self.fix_keep();
    }

    fn problem_with(&self, disk: &DiskInfo) -> Option<String> {
        if disk.is_system {
            return Some("This computer is running from this disk".into());
        }
        if disk.has_volumes {
            return Some("It has file systems mounted, so it looks like a PC disk".into());
        }
        if self.info.in_use.contains(&format!("disk:{}", disk.id)) {
            return Some("Partitions from it are mounted, unmount them first".into());
        }
        if self.backup_length > disk.length {
            return Some(format!("Too small, the backup is {}", size::format(self.backup_length)));
        }
        None
    }

    pub fn backup_problem(&self) -> Option<&str> {
        self.backup_problem.as_deref()
    }

    /// what is known about the backup file, shown under its name
    pub fn backup_note(&self) -> String {
        if self.backup_problem.is_some() {
            return String::new();
        }
        let length = size::format(self.backup_length);
        if backup::read_checksum(Path::new(self.backup_path.trim())).is_some() {
            format!(
                "{length}. Its checksum file was found, so it will be checked for damage before anything is written."
            )
        } else {
            format!("{length}. There's no checksum file beside it, so it can't be checked for damage first.")
        }
    }

    pub fn select(&mut self, index: Option<usize>) {
        self.selected = index.filter(|&i| self.targets.get(i).is_some_and(RestoreTarget::enabled));
        self.fix_keep();
    }

    pub fn selected_target(&self) -> Option<&RestoreTarget> {
        self.selected.and_then(|i| self.targets.get(i))
    }

    fn sector_of(&self, target: &RestoreTarget) -> Option<&SecuritySector> {
        self.info.sectors.get(&target.disk.id)
    }

    fn keep_problem(&self) -> Option<String> {
        let target = self.selected_target()?;
        security::keep_problem(self.backup_visible, self.sector_of(target))
    }

    /// Whether the drive can keep its own first 512 KB: it needs one, and the console has to see it at
    /// the same size as the drive the backup came from.
    pub fn can_keep_header(&self) -> bool {
        self.backup_problem.is_none() && self.selected_target().is_some() && self.keep_problem().is_none()
    }

    pub fn keep_header(&self) -> bool {
        self.keep_header && self.can_keep_header()
    }

    pub fn set_keep_header(&mut self, value: bool) {
        self.keep_header = value && self.can_keep_header();
    }

    fn fix_keep(&mut self) {
        if self.keep_header && !self.can_keep_header() {
            self.keep_header = false;
        }
    }

    pub fn keep_header_note(&self) -> String {
        let Some(target) = self.selected_target() else {
            return "Pick a drive to see whether it can keep its own.".into();
        };
        if self.backup_problem.is_some() {
            return String::new();
        }
        match self.keep_problem() {
            Some(problem) => problem,
            None => format!(
                "This drive has its own security sector (serial {}) and the console sees it at the same size as the original, so it can keep it.",
                self.sector_of(target).map(|s| s.serial.as_str()).unwrap_or("")
            ),
        }
    }

    pub fn confirmation_phrase(&self) -> String {
        match self.selected_target() {
            Some(t) => safety::confirmation_phrase(&t.disk),
            None => "the disk name".into(),
        }
    }

    pub fn warning(&self) -> String {
        let what = match self.selected_target() {
            Some(t) => t.disk.display(),
            None => "the drive you pick".into(),
        };
        if self.keep_header() {
            format!(
                "Everything on {what} except its own security sector (the first 512 KB) will be overwritten with the backup. That can't be undone."
            )
        } else {
            format!("Everything on {what} will be overwritten with the backup. That can't be undone.")
        }
    }

    /// The backup is marked incomplete, so restoring it means writing zeros where data was.
    pub fn backup_incomplete(&self) -> bool {
        self.backup_incomplete
    }

    pub fn can_restore(&self) -> bool {
        self.backup_problem.is_none()
            && (!self.backup_incomplete || self.allow_incomplete)
            && self
                .selected_target()
                .is_some_and(|t| t.enabled() && safety::is_confirmed(&t.disk, Some(&self.confirm)))
    }

    pub fn build_request(&self) -> Option<RestoreRequest> {
        let target = self.selected_target()?;
        self.can_restore().then(|| RestoreRequest {
            backup: PathBuf::from(self.backup_path.trim()),
            target: target.disk.clone(),
            verify: self.verify,
            keep_header: self.keep_header(),
            allow_incomplete: self.backup_incomplete && self.allow_incomplete,
        })
    }
}

/// how big the console would see the drive this backup came from, which its security sector says
fn visible_length_of(path: &str) -> u64 {
    FileDevice::open(path, false)
        .ok()
        .and_then(|image| layout::visible_length(&image).ok())
        .unwrap_or(0)
}

// ---- how to mount, and the label ----

/// Most a volume label can hold.
pub const MAX_LABEL_LENGTH: usize = 15;

/// What was picked in the mount options window. It applies to mounting, and Check and Label look
/// through the changes file too, so what they show is what the mount shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MountChoices {
    /// Keep every change in a separate file and leave the drive itself alone.
    pub try_out: bool,
    pub changes_file: String,
    /// Shorten names longer than 42 characters instead of refusing them.
    pub cut_names: bool,
    /// Linux and macOS: the folder to mount on, typed or picked, such as /mnt/xbox. Empty means
    /// the usual place, a folder named after the partition inside freeXplorer-rs in the home folder.
    pub mount_point: String,
    /// Linux and macOS: who the files belong to, and which permission bits nobody gets.
    /// Empty means the usual.
    pub owner: String,
    pub group: String,
    pub mask: String,
}

/// Octal like a umask, 022 or 0077. None if it isn't one.
pub fn parse_mask(text: &str) -> Option<u32> {
    let value = u32::from_str_radix(text.trim().trim_start_matches("0o"), 8).ok()?;
    (value <= 0o777).then_some(value)
}

impl MountChoices {
    /// Run with sudo, the files should belong to the person who ran it and not to root, so the
    /// owner and group start as theirs. Anyone can empty them.
    pub fn new() -> MountChoices {
        let mut choices = MountChoices::default();
        if !cfg!(windows) {
            let number = |name: &str| std::env::var(name).ok().filter(|v| v.parse::<u32>().is_ok());
            choices.owner = number("SUDO_UID").unwrap_or_default();
            choices.group = number("SUDO_GID").unwrap_or_default();
        }
        choices
    }

    /// Where the changes go, if try-out mode is on and a file was named.
    pub fn changes_path(&self) -> Option<PathBuf> {
        let text = self.changes_file.trim();
        (self.try_out && !text.is_empty()).then(|| std::path::absolute(text).unwrap_or_else(|_| PathBuf::from(text)))
    }

    /// Why these choices can't be used, if they can't.
    pub fn problem(&self) -> Option<String> {
        self.changes_problem()
            .or_else(|| self.mount_point_problem())
            .or_else(|| self.owner_problem())
    }

    /// What is found out about the mount folder before mounting. None for the usual place, and on
    /// Windows, which has no mount folders.
    pub fn mount_point_check(&self) -> Option<fx_mount::MountPointCheck> {
        if cfg!(windows) {
            return None;
        }
        fx_mount::check_mount_point(&self.mount_point)
    }

    /// Why the mount folder can't be used, if it can't.
    pub fn mount_point_problem(&self) -> Option<String> {
        self.mount_point_check().and_then(|check| check.problem)
    }

    /// The folder to hand to the mount, absolute. None means the usual place.
    pub fn mount_folder(&self) -> Option<String> {
        if cfg!(windows) {
            return None;
        }
        fx_mount::resolve_mount_point(&self.mount_point).map(|p| p.to_string_lossy().into_owned())
    }

    /// The part of `problem` about the changes file, which is all that Check and Label care about.
    pub fn changes_problem(&self) -> Option<String> {
        if self.try_out {
            let text = self.changes_file.trim();
            if text.is_empty() {
                return Some("Say where to keep the changes.".into());
            }
            let path = Path::new(text);
            if path.is_dir() {
                return Some("That is a folder, give the changes file a name.".into());
            }
            if let Some(folder) = path.parent().filter(|f| !f.as_os_str().is_empty())
                && !folder.is_dir()
            {
                return Some("The folder for the changes file doesn't exist.".into());
            }
        }
        None
    }

    fn owner_problem(&self) -> Option<String> {
        if !cfg!(windows) {
            for (text, what) in [(&self.owner, "owner"), (&self.group, "group")] {
                if !text.trim().is_empty() && text.trim().parse::<u32>().is_err() {
                    return Some(format!(
                        "The {what} is a number, like the one \"id -{}\" prints.",
                        &what[..1]
                    ));
                }
            }
            if !self.mask.trim().is_empty() && parse_mask(&self.mask).is_none() {
                return Some("The mask is an octal number like 022 or 077.".into());
            }
        }
        None
    }

    /// What the mount is told. Meant for choices that have no problem, a bad number is left out.
    pub fn mount_options(&self) -> fx_mount::MountOptions {
        let id = |text: &String| text.trim().parse::<u32>().ok();
        fx_mount::MountOptions {
            uid: id(&self.owner),
            gid: id(&self.group),
            mask: parse_mask(&self.mask),
            fuse_options: Vec::new(),
        }
    }

    /// A few words for the toolbar when something unusual is switched on.
    pub fn summary(&self) -> Option<String> {
        let mut parts = Vec::new();
        if let Some(path) = self.changes_path() {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            parts.push(format!("try-out mode, changes go to {name}"));
        }
        if let Some(folder) = self.mount_folder() {
            parts.push(format!("mounts on {folder}"));
        }
        if self.cut_names {
            parts.push("long names are shortened".into());
        }
        (!parts.is_empty()).then(|| parts.join(", "))
    }
}

/// What the label window needs to know, read from the partition before it opens.
#[derive(Debug, Clone)]
pub struct LabelInfo {
    pub key: String,
    pub part_id: String,
    pub part_name: String,
    pub current: Option<String>,
    /// Where the new label goes. None means the drive (or the backup file) itself.
    pub changes_file: Option<PathBuf>,
    pub is_image_file: bool,
}

#[derive(Debug, Clone)]
pub struct LabelForm {
    pub info: LabelInfo,
    pub text: String,
}

impl LabelForm {
    pub fn new(info: LabelInfo) -> LabelForm {
        LabelForm {
            text: info.current.clone().unwrap_or_default(),
            info,
        }
    }

    pub fn heading(&self) -> String {
        format!("Label of {}", self.info.part_name)
    }

    /// What saving does to what, said before it happens.
    pub fn effect(&self) -> String {
        match (&self.info.changes_file, self.info.is_image_file) {
            (Some(file), _) => format!(
                "Try-out mode is on: the new label goes to {} and the drive itself isn't touched.",
                file.display()
            ),
            (None, true) => "This writes to the backup file.".into(),
            (None, false) => {
                "This writes to the drive. Only the label changes, but have a backup of anything you care about.".into()
            }
        }
    }

    pub fn problem(&self) -> Option<String> {
        (self.text.trim().chars().count() > MAX_LABEL_LENGTH)
            .then(|| format!("A label can have {MAX_LABEL_LENGTH} characters at most."))
    }

    pub fn is_changed(&self) -> bool {
        self.text.trim() != self.info.current.as_deref().unwrap_or("")
    }

    pub fn can_save(&self) -> bool {
        self.problem().is_none() && self.is_changed()
    }

    /// The new label, empty to remove it.
    pub fn new_label(&self) -> Option<String> {
        self.can_save().then(|| self.text.trim().to_string())
    }
}

/// What the tests of this window share.
#[cfg(test)]
pub(crate) mod fixtures {
    use std::io::{Seek, SeekFrom, Write};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use fx_core::device::Device;
    use fx_core::fatx::{self, FormatOptions};
    use fx_core::usb::UsbDataDevice;

    /// The folder of a USB drive the way a console leaves it, 580 MiB together, and its content
    /// partition formatted at 512 MiB. Gives the folder it is mounted in.
    pub(crate) fn usb_stick(dir: &Path) -> PathBuf {
        let mount = dir.join("stick");
        let folder = mount.join("Xbox360");
        std::fs::create_dir_all(&folder).unwrap();
        let mib = 1u64 << 20;
        let sizes = [mib, mib, 256 * mib, 256 * mib, 66 * mib];
        for (i, length) in sizes.iter().enumerate() {
            std::fs::File::create(folder.join(format!("Data{i:04}")))
                .unwrap()
                .set_len(*length)
                .unwrap();
        }
        {
            let mut first = std::fs::OpenOptions::new()
                .write(true)
                .open(folder.join("Data0000"))
                .unwrap();
            first.seek(SeekFrom::Start(0x240)).unwrap();
            first.write_all(&sizes[2..].iter().sum::<u64>().to_be_bytes()).unwrap();
        } // Close Data0000 before UsbDataDevice opens it again (required on Windows).
        let device: Device = Arc::new(UsbDataDevice::open(&mount, true).unwrap());
        fatx::format(
            &device,
            0x2000_0000,
            device.len() - 0x2000_0000,
            &FormatOptions::default(),
            |_| {},
        )
        .unwrap();
        mount
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fx_core::device::MemoryDevice;
    use fx_core::xbox360::scanner;

    fn disk(id: &str, length: u64, system: bool, volumes: bool) -> DiskInfo {
        DiskInfo {
            id: id.into(),
            path: String::new(),
            length,
            sector_size: 512,
            physical_sector_size: 0,
            model: "Test".into(),
            serial: String::new(),
            bus: "USB".into(),
            removable: true,
            has_volumes: volumes,
            is_system: system,
        }
    }

    fn console_scan(length: u64) -> DriveScan {
        let device = MemoryDevice::new(length);
        let device: fx_core::Device = std::sync::Arc::new(device);
        fx_core::xbox360::formatter::format(
            &device,
            &["sysext", "sysext2", "compat", "content"],
            &Default::default(),
            |_, _| {},
        )
        .unwrap();
        scanner::scan(device.as_ref()).unwrap()
    }

    fn format_form(disk: Option<DiskInfo>) -> FormatForm {
        FormatForm::new(FormatInfo {
            title: "Disk 3".into(),
            disk,
            layout_fits: true,
            scan: console_scan(6 << 30),
        })
    }

    #[test]
    fn a_usb_drive_is_a_row_known_by_its_path_that_cant_be_formatted() {
        let dir = tempfile::tempdir().unwrap();
        let stick = super::fixtures::usb_stick(dir.path());
        let row = SourceRow::from_usb(&stick).unwrap();
        assert_eq!(row.kind, SourceKind::Usb);
        // the path itself, which is also what the command line tool is told to open
        assert_eq!(row.key, std::path::absolute(&stick).unwrap().to_string_lossy());
        assert!(Path::new(&row.key).is_dir());
        assert!(row.title.contains("stick"), "{}", row.title);
        assert!(
            row.subtitle.contains("580 MB") && row.subtitle.contains("5 files"),
            "{}",
            row.subtitle
        );
        assert!(row.note.as_deref().is_some_and(|n| n.contains("can't be formatted")));
        assert!(row.disk.is_none() && row.image.is_none());
        assert!(row.usb.as_ref().unwrap().ends_with("Xbox360"), "{:?}", row.usb);
        // the folder with the files in it is as good as the one the stick is mounted in
        assert_eq!(SourceRow::from_usb(&stick.join("Xbox360")).unwrap().usb, row.usb);
    }

    #[test]
    fn a_folder_that_isnt_a_usb_drive_is_refused_with_the_reason() {
        let dir = tempfile::tempdir().unwrap();
        let err = SourceRow::from_usb(dir.path()).err().unwrap();
        assert!(err.contains("isn't the folder of a USB drive"), "{err}");
        assert!(err.contains("there is no Data0000"), "{err}");
    }

    #[test]
    fn applying_changes_to_a_usb_drive_checks_the_room_for_its_backup_against_its_real_length() {
        let dir = tempfile::tempdir().unwrap();
        let stick = super::fixtures::usb_stick(dir.path());
        let source = SourceRow::from_usb(&stick).unwrap();
        let device = fx_core::usb::UsbDataDevice::open(&stick, false).unwrap();
        let scan = scanner::scan(&device).unwrap();
        assert_eq!(scan.kind, DriveKind::UsbDrive);
        let part = PartRow {
            detected: scan.partitions.iter().find(|p| p.id() == "content").unwrap().clone(),
            format: String::new(),
            mount: None,
        };
        let form = ChangesForm::new(&source, &part, dir.path().join("try.fxdiff"), dir.path());
        assert_eq!(form.length, 580 << 20);
        assert_eq!(form.spec, source.key);
    }

    #[test]
    fn a_usb_drive_is_summed_up_like_the_other_kinds() {
        let dir = tempfile::tempdir().unwrap();
        let stick = super::fixtures::usb_stick(dir.path());
        let device = fx_core::usb::UsbDataDevice::open(&stick, false).unwrap();
        let scan = scanner::scan(&device).unwrap();
        let loaded = scan
            .partitions
            .iter()
            .map(|p| PartRow {
                detected: p.clone(),
                format: String::new(),
                mount: None,
            })
            .collect::<Vec<_>>();
        let usable = loaded.iter().filter(|p| p.can_mount()).count();
        let text = drive_summary("Photos", &scan, usable);
        assert!(text.contains("Xbox 360 USB drive"), "{text}");
        assert!(text.contains("1 partition you can open"), "{text}");
    }

    #[test]
    fn a_disk_row_says_why_it_is_risky() {
        assert_eq!(
            SourceRow::from_disk(&disk("1", 1 << 30, true, true)).note.as_deref(),
            Some("This computer is running from this disk")
        );
        assert!(SourceRow::from_disk(&disk("2", 1 << 30, false, true)).note.is_some());
        assert!(SourceRow::from_disk(&disk("4", 1 << 30, false, false)).note.is_none());
    }

    #[test]
    fn partition_status_follows_what_is_there() {
        let scan = console_scan(6 << 30);
        let row = |id: &str| PartRow {
            detected: scan.partitions.iter().find(|p| p.id() == id).unwrap().clone(),
            format: String::new(),
            mount: None,
        };
        assert_eq!(row("syscache").status(), "Cache, not browsable");
        assert_eq!(row("content").status(), "Ready to mount");
        let mut mounted = row("content");
        mounted.mount = Some(MountState {
            point: "X:".into(),
            read_only: true,
        });
        assert_eq!(mounted.status(), "Mounted as X: (read-only)");
        mounted.mount = Some(MountState {
            point: "/mnt/xbox".into(),
            read_only: false,
        });
        assert_eq!(mounted.status(), "Mounted in a folder (read/write)");
    }

    #[test]
    fn applying_changes_to_a_real_drive_needs_its_name_typed_and_hands_it_on() {
        let dir = tempfile::tempdir().unwrap();
        let scan = console_scan(6 << 30);
        let part = PartRow {
            detected: scan.partitions.iter().find(|p| p.id() == "content").unwrap().clone(),
            format: String::new(),
            mount: None,
        };
        let source = SourceRow::from_disk(&disk("3", 6 << 30, false, false));
        let mut form = ChangesForm::new(&source, &part, dir.path().join("try.fxdiff"), dir.path());
        form.backup = dir.path().join("before.img").to_string_lossy().into_owned();
        form.refresh();
        assert_eq!(form.spec, "disk:3");
        assert_eq!(form.confirmation_phrase(), "disk 3");

        // a tick is for a backup file, a real drive wants the words
        form.understood = true;
        assert!(!form.can_apply());
        form.typed = "disk 4".into();
        assert!(form.apply_args().is_none());
        form.typed = "disk 3".into();
        let args = form.apply_args().unwrap();
        assert_eq!(&args[..3], ["diff", "apply", "disk:3"]);
        assert_eq!(&args[args.len() - 2..], ["--confirm", "disk 3"]);
        assert!(
            !args.contains(&"--yes".to_string()),
            "a real drive is never confirmed with --yes"
        );

        // and the place for the backup still has to be fine
        form.backup = String::new();
        form.refresh();
        assert!(form.apply_args().is_none());
    }

    #[test]
    fn reviewing_and_discarding_name_the_partition_and_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let scan = console_scan(6 << 30);
        let part = PartRow {
            detected: scan.partitions.iter().find(|p| p.id() == "content").unwrap().clone(),
            format: String::new(),
            mount: None,
        };
        let source = SourceRow::from_disk(&disk("3", 6 << 30, false, false));
        let file = dir.path().join("try.fxdiff");
        let form = ChangesForm::new(&source, &part, file.clone(), dir.path());
        let file = file.to_string_lossy().into_owned();
        assert_eq!(
            form.review_args(),
            ["diff", "list", "disk:3", "content", "--diff", file.as_str()]
        );
        assert_eq!(form.discard_args(), ["diff", "discard", file.as_str(), "--yes"]);
        assert_eq!(form.file_name(), "try.fxdiff");
    }

    #[test]
    fn format_needs_the_disk_to_be_typed() {
        let mut form = format_form(Some(disk("3", 6 << 30, false, false)));
        assert!(!form.can_format());
        assert_eq!(form.confirmation_phrase(), "disk 3");
        form.confirm = " Disk 3 ".into();
        assert!(form.can_format());
        assert!(form.build_request().is_some());
        form.confirm = "disk 4".into();
        assert!(!form.can_format());
    }

    #[test]
    fn an_image_only_needs_the_word_format() {
        let mut form = format_form(None);
        form.confirm = "format".into();
        assert!(form.can_format());
    }

    #[test]
    fn existing_system_partitions_are_left_unticked() {
        let form = format_form(None);
        let ticked: Vec<&str> = form
            .choices
            .iter()
            .filter(|c| c.selected)
            .map(|c| c.id.as_str())
            .collect();
        // all four exist on this drive, so only content and compat are on
        assert_eq!(ticked, ["compat", "content"]);
        assert!(form.compat_is_formatted);
    }

    #[test]
    fn labels_and_sizes_are_checked() {
        let mut form = format_form(None);
        form.confirm = "format".into();
        form.label = "x".repeat(16);
        assert!(form.label_problem().is_some() && !form.can_format());
        form.label = "Games".into();
        assert!(form.can_format());

        form.limit_content = true;
        assert!(!form.can_format(), "a limit with no size isn't a choice yet");
        form.content_gigabytes = "abc".into();
        assert_eq!(
            form.content_size_problem().as_deref(),
            Some("Type a number of gigabytes.")
        );
        form.content_gigabytes = "0.001".into();
        assert_eq!(form.content_size_problem().as_deref(), Some("That's too small."));
        form.content_gigabytes = "9999".into();
        assert!(form.content_size_problem().unwrap().starts_with("That's more than"));
        form.content_gigabytes = "1".into();
        assert!(form.can_format());
        assert_eq!(form.build_request().unwrap().content_length, 1 << 30);
    }

    #[test]
    fn compat_only_ignores_the_rest() {
        let mut form = format_form(None);
        form.confirm = "format".into();
        form.compat_only = true;
        form.label = "x".repeat(40);
        let request = form.build_request().unwrap();
        assert_eq!(request.partition_ids, ["compat"]);
        assert!(request.label.is_none());
        assert!(form.compat_note().contains("erased and made again"));
        form.compat_original_style = true;
        assert_eq!(form.build_request().unwrap().compat_flavor, Flavor::Xbox);
    }

    #[test]
    fn an_image_that_is_too_small_for_the_layout_is_formatted_whole() {
        let form = FormatForm::new(FormatInfo {
            title: "tiny.img".into(),
            disk: None,
            layout_fits: false,
            scan: scanner::scan(&MemoryDevice::new(64 << 20)).unwrap(),
        });
        assert!(form.whole_image && !form.show_modes() && form.choices.is_empty());
    }

    #[test]
    fn the_backup_form_asks_for_a_place() {
        let dir = tempfile::tempdir().unwrap();
        let mut form = BackupForm::new(disk("4", 8 << 20, false, false), dir.path(), "a.img");
        assert!(form.can_create());
        form.path = String::new();
        form.refresh();
        assert_eq!(form.problem(), Some("Say where to save it."));
        form.path = dir
            .path()
            .join("no-such-folder")
            .join("a.img")
            .to_string_lossy()
            .into_owned();
        form.refresh();
        assert_eq!(form.problem(), Some("That folder doesn't exist."));
        std::fs::write(dir.path().join("taken.img"), b"x").unwrap();
        form.path = dir.path().join("taken.img").to_string_lossy().into_owned();
        form.refresh();
        assert!(!form.can_create());
        assert!(form.build_request().is_none());
    }

    fn restore_info(dir: &Path, disks: Vec<DiskInfo>) -> (RestoreInfo, PathBuf) {
        let backup = dir.join("b.img");
        std::fs::write(&backup, vec![1u8; 4 << 20]).unwrap();
        (
            RestoreInfo {
                disks,
                backup: Some(backup.clone()),
                in_use: ["disk:6".to_string()].into(),
                sectors: HashMap::new(),
            },
            backup,
        )
    }

    #[test]
    fn restore_greys_out_the_risky_disks_and_lists_good_ones_first() {
        let dir = tempfile::tempdir().unwrap();
        let (info, _) = restore_info(
            dir.path(),
            vec![
                disk("0", 100 << 20, false, true),
                disk("1", 100 << 20, true, true),
                disk("5", 100 << 20, false, false),
                disk("6", 100 << 20, false, false),
                disk("7", 1 << 20, false, false),
            ],
        );
        let form = RestoreForm::new(info);
        assert_eq!(form.targets[0].disk.id, "5");
        assert!(form.targets[1..].iter().all(|t| !t.enabled()));
        let problem = |id: &str| {
            form.targets
                .iter()
                .find(|t| t.disk.id == id)
                .unwrap()
                .problem
                .clone()
                .unwrap()
        };
        assert!(problem("1").contains("running from"));
        assert!(problem("0").contains("file systems mounted"));
        assert!(problem("6").contains("unmount"));
        assert!(problem("7").contains("Too small"));
    }

    #[test]
    fn restore_needs_the_disk_typed_and_ignores_greyed_picks() {
        let dir = tempfile::tempdir().unwrap();
        let (info, backup) = restore_info(
            dir.path(),
            vec![disk("5", 100 << 20, false, false), disk("1", 100 << 20, true, true)],
        );
        let mut form = RestoreForm::new(info);
        let bad = form.targets.iter().position(|t| t.disk.id == "1").unwrap();
        form.select(Some(bad));
        assert!(form.selected_target().is_none());

        form.select(Some(0));
        assert!(!form.can_restore());
        form.confirm = "disk 5".into();
        assert!(form.can_restore());
        let request = form.build_request().unwrap();
        assert_eq!(request.backup, backup);
        assert!(!request.keep_header);
    }

    #[test]
    fn an_incomplete_backup_is_only_restored_when_it_was_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let (info, backup) = restore_info(dir.path(), vec![disk("5", 100 << 20, false, false)]);
        // a report beside it, the way a tolerant backup leaves one
        std::fs::write(
            format!("{}.bad-sectors.txt", backup.display()),
            "0x1000\t512\tunreadable\n",
        )
        .unwrap();
        let mut form = RestoreForm::new(info);
        assert!(form.backup_incomplete());
        form.select(Some(0));
        form.confirm = "disk 5".into();
        // typing the drive isn't enough
        assert!(!form.can_restore());
        assert!(form.build_request().is_none());
        form.allow_incomplete = true;
        assert!(form.can_restore());
        assert!(form.build_request().unwrap().allow_incomplete);

        // pointing at a complete backup forgets what was accepted for the other one
        let complete = dir.path().join("fine.img");
        std::fs::write(&complete, vec![1u8; 4 << 20]).unwrap();
        form.backup_path = complete.to_string_lossy().into_owned();
        form.refresh();
        assert!(!form.backup_incomplete() && !form.allow_incomplete);
        assert!(form.can_restore());
        assert!(!form.build_request().unwrap().allow_incomplete);
    }

    #[test]
    fn the_list_of_drives_says_how_each_one_is_addressed() {
        let plain = SourceRow::from_disk(&disk("3", 100 << 20, false, false));
        assert!(plain.subtitle.ends_with("512 B sectors"), "{}", plain.subtitle);
        assert_eq!(plain.note, None);

        let mut four_k = disk("4", 100 << 20, false, false);
        four_k.sector_size = 4096;
        four_k.physical_sector_size = 4096;
        let row = SourceRow::from_disk(&four_k);
        assert!(row.subtitle.ends_with("4096 B sectors"), "{}", row.subtitle);
        assert!(
            row.note.as_deref().unwrap().contains("4096-byte sectors"),
            "{:?}",
            row.note
        );

        // the warnings that were there come first
        four_k.has_volumes = true;
        assert!(
            SourceRow::from_disk(&four_k)
                .note
                .unwrap()
                .contains("file systems mounted")
        );
    }

    #[test]
    fn restore_without_a_backup_is_not_possible() {
        let dir = tempfile::tempdir().unwrap();
        let (mut info, _) = restore_info(dir.path(), vec![disk("5", 100 << 20, false, false)]);
        info.backup = None;
        let mut form = RestoreForm::new(info);
        assert_eq!(form.backup_problem(), Some("Pick the backup file."));
        form.select(Some(0));
        form.confirm = "disk 5".into();
        assert!(!form.can_restore());
        form.backup_path = "nothing-here.img".into();
        form.refresh();
        assert_eq!(form.backup_problem(), Some("That file doesn't exist."));
    }

    #[test]
    fn keeping_the_header_needs_a_matching_security_sector() {
        let dir = tempfile::tempdir().unwrap();
        let (mut info, _) = restore_info(dir.path(), vec![disk("5", 100 << 20, false, false)]);
        let mut form = RestoreForm::new(info.clone());
        form.select(Some(0));
        form.set_keep_header(true);
        assert!(!form.keep_header(), "no security sector on the drive, nothing to keep");

        // a drive whose console size matches the backup's visible length (no claim in the backup = whole file)
        info.sectors.insert(
            "5".into(),
            SecuritySector {
                serial: "WD-TEST".into(),
                claimed_length: 4 << 20,
            },
        );
        let mut form = RestoreForm::new(info);
        form.select(Some(0));
        assert!(form.can_keep_header());
        form.set_keep_header(true);
        assert!(form.keep_header());
        assert!(form.build_request().is_none());
        form.confirm = "disk 5".into();
        assert!(form.build_request().unwrap().keep_header);
    }

    #[test]
    fn mount_choices_start_plain_and_say_nothing() {
        let choices = MountChoices::default();
        assert!(choices.problem().is_none());
        assert!(choices.summary().is_none());
        assert!(choices.changes_path().is_none());
        let options = choices.mount_options();
        assert_eq!((options.uid, options.gid, options.mask), (None, None, None));
    }

    #[test]
    fn try_out_mode_needs_a_file_in_a_folder_that_exists() {
        let dir = tempfile::tempdir().unwrap();
        let mut choices = MountChoices {
            try_out: true,
            ..Default::default()
        };
        assert!(choices.problem().unwrap().contains("where"));
        assert!(choices.changes_path().is_none());

        choices.changes_file = dir.path().to_string_lossy().into_owned();
        assert!(choices.problem().unwrap().contains("folder"));

        choices.changes_file = dir
            .path()
            .join("missing")
            .join("try.fxdiff")
            .to_string_lossy()
            .into_owned();
        assert!(choices.problem().unwrap().contains("doesn't exist"));

        choices.changes_file = dir.path().join("try.fxdiff").to_string_lossy().into_owned();
        assert!(choices.problem().is_none());
        assert!(choices.changes_path().unwrap().ends_with("try.fxdiff"));
        assert_eq!(choices.summary().unwrap(), "try-out mode, changes go to try.fxdiff");

        // a file that is named but not switched on does nothing
        choices.try_out = false;
        assert!(choices.problem().is_none() && choices.changes_path().is_none() && choices.summary().is_none());
    }

    #[cfg(not(windows))]
    #[test]
    fn owner_group_and_mask_are_checked_and_handed_to_the_mount() {
        let mut choices = MountChoices {
            owner: "1000".into(),
            group: " 100 ".into(),
            mask: "077".into(),
            ..Default::default()
        };
        assert!(choices.problem().is_none());
        let options = choices.mount_options();
        assert_eq!(
            (options.uid, options.gid, options.mask),
            (Some(1000), Some(100), Some(0o077))
        );

        for (owner, group, mask, wants) in [
            ("root", "", "", "owner"),
            ("", "-3", "", "group"),
            ("", "", "999", "mask"),
            ("", "", "1000", "mask"),
        ] {
            choices.owner = owner.into();
            choices.group = group.into();
            choices.mask = mask.into();
            let problem = choices.problem().unwrap_or_default();
            assert!(problem.contains(wants), "{owner:?} {group:?} {mask:?}: {problem}");
        }
    }

    #[test]
    fn masks_are_octal() {
        assert_eq!(parse_mask("022"), Some(0o022));
        assert_eq!(parse_mask(" 0o27 "), Some(0o027));
        assert_eq!(parse_mask("0"), Some(0));
        assert_eq!(parse_mask("777"), Some(0o777));
        for bad in ["", "8", "1000", "-1", "rwx"] {
            assert_eq!(parse_mask(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn cutting_names_is_mentioned_in_the_summary() {
        let choices = MountChoices {
            cut_names: true,
            ..Default::default()
        };
        assert_eq!(choices.summary().unwrap(), "long names are shortened");
    }

    fn label_info(current: Option<&str>, changes: Option<&str>, image: bool) -> LabelInfo {
        LabelInfo {
            key: "disk:3".into(),
            part_id: "content".into(),
            part_name: "Content".into(),
            current: current.map(str::to_string),
            changes_file: changes.map(PathBuf::from),
            is_image_file: image,
        }
    }

    #[test]
    fn the_label_window_starts_with_the_current_label_and_wants_a_change() {
        let mut form = LabelForm::new(label_info(Some("Xbox Games"), None, false));
        assert_eq!(form.text, "Xbox Games");
        assert!(!form.can_save(), "nothing was changed");
        form.text = "Games".into();
        assert_eq!(form.new_label().as_deref(), Some("Games"));
        form.text = "  ".into();
        assert_eq!(form.new_label().as_deref(), Some(""), "empty removes the label");
        form.text = "Xbox Games ".into();
        assert!(!form.can_save(), "only a space was added");

        let blank = LabelForm::new(label_info(None, None, false));
        assert_eq!(blank.text, "");
        assert!(!blank.can_save());
    }

    #[test]
    fn a_label_is_at_most_15_characters() {
        let mut form = LabelForm::new(label_info(None, None, false));
        form.text = "x".repeat(15);
        assert!(form.can_save());
        form.text = "x".repeat(16);
        assert!(!form.can_save());
        assert!(form.problem().unwrap().contains("15"));
        assert!(form.new_label().is_none());
    }

    #[test]
    fn the_label_window_says_where_the_label_goes() {
        let drive = LabelForm::new(label_info(None, None, false)).effect();
        assert!(drive.contains("writes to the drive"), "{drive}");
        let file = LabelForm::new(label_info(None, None, true)).effect();
        assert!(file.contains("backup file"), "{file}");
        let tried = LabelForm::new(label_info(None, Some("/tmp/try.fxdiff"), false)).effect();
        assert!(
            tried.contains("try.fxdiff") && tried.contains("isn't touched"),
            "{tried}"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn the_mount_folder_is_checked_and_handed_on_absolute() {
        let dir = tempfile::tempdir().unwrap();
        let mut choices = MountChoices::default();
        // not given: the usual place, nothing to say
        assert!(choices.mount_point_check().is_none() && choices.mount_folder().is_none());
        assert!(choices.problem().is_none());

        choices.mount_point = dir.path().to_string_lossy().into_owned();
        assert!(choices.mount_point_problem().is_none());
        assert_eq!(choices.mount_folder().unwrap(), dir.path().to_string_lossy());
        assert!(choices.summary().unwrap().starts_with("mounts on "));

        // a folder with things in it stops the mount, whatever else is chosen
        std::fs::write(dir.path().join("x"), b"1").unwrap();
        assert!(choices.problem().unwrap().contains("isn't empty"));

        // one that doesn't exist yet is fine, it is made
        choices.mount_point = dir.path().join("new").to_string_lossy().into_owned();
        assert!(choices.problem().is_none());
        assert!(choices.mount_point_check().unwrap().will_create);
    }

    #[cfg(not(windows))]
    #[test]
    fn a_problem_with_the_changes_file_is_reported_before_one_with_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("x"), b"1").unwrap();
        let choices = MountChoices {
            try_out: true,
            mount_point: dir.path().to_string_lossy().into_owned(),
            ..Default::default()
        };
        assert!(choices.problem().unwrap().contains("where to keep"));
    }
}
