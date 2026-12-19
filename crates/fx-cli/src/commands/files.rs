use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chrono::NaiveDateTime;
use fx_core::fatx::{self, Attributes, FatxVolume, NodeId, NodeInfo, name, time};
use fx_core::xbox360::scanner;
use fx_core::{Error, ErrorKind, size};
use sha2::{Digest, Sha256};

use crate::args::Args;
use crate::target::{Session, TargetOptions, split_partition};
use crate::{CliError, Context, Outcome, say, say_err};

const CHUNK: usize = 1 << 20;

fn not_found(path: &str) -> CliError {
    CliError::Failed(format!("{path} doesn't exist"))
}

pub fn ls(args: &[String], ctx: &mut Context) -> Outcome {
    let a = Args::parse(args, &TargetOptions::values(&[]))?;
    a.reject_unknown(&TargetOptions::known(&["long"]))?;
    let spec = a.require(0, "target")?;
    let opts = TargetOptions::from_args(&a)?;
    let (partition, rest) = split_partition(a.positional.get(1..).unwrap_or_default());
    let path = rest.first().map_or("\\", String::as_str);

    let mut session = Session::open_with(spec, partition.as_deref(), false, false, &opts)?;
    let vol = &mut session.volume;
    let node = vol.find(path)?.ok_or_else(|| not_found(path))?;
    let info = vol.info(node);

    if !info.is_directory {
        print_entry(ctx, &info, a.has("long"));
        return Ok(0);
    }
    let mut children = vol.children(node)?;
    children.sort_by_key(|c| (!c.is_directory, c.name.to_lowercase()));
    for child in &children {
        print_entry(ctx, child, a.has("long"));
    }
    Ok(0)
}

fn print_entry(ctx: &mut Context, node: &NodeInfo, detailed: bool) {
    let name = if node.is_directory {
        format!("{}\\", node.name)
    } else {
        node.name.clone()
    };
    if !detailed {
        say!(ctx, "{name}");
        return;
    }
    let size = if node.is_directory {
        "<dir>".to_string()
    } else {
        node.size.to_string()
    };
    let flag = |attr: Attributes, on: char| if node.attributes.contains(attr) { on } else { '-' };
    say!(
        ctx,
        "{}{}{} {:>12} {}  {name}",
        flag(Attributes::READ_ONLY, 'r'),
        flag(Attributes::HIDDEN, 'h'),
        flag(Attributes::SYSTEM, 's'),
        size,
        node.modified.format("%Y-%m-%d %H:%M")
    );
}

// ---- copying ----

struct Stats<'a, 'b> {
    ctx: &'a mut Context<'b>,
    quiet: bool,
    started: Instant,
    files: u64,
    failures: u64,
    bytes: u64,
    /// The cluster of every folder that has been gone into, so that one whose entry points at
    /// the cluster of one of them (damage) is not gone into again.
    folders_seen: HashSet<u32>,
}

impl<'a, 'b> Stats<'a, 'b> {
    fn new(ctx: &'a mut Context<'b>, quiet: bool) -> Self {
        Stats {
            ctx,
            quiet,
            started: Instant::now(),
            files: 0,
            failures: 0,
            bytes: 0,
            folders_seen: HashSet::new(),
        }
    }

    fn note(&mut self, line: &str) {
        if !self.quiet {
            say!(self.ctx, "{line}");
        }
    }

    fn fail(&mut self, line: &str) {
        self.failures += 1;
        say_err!(self.ctx, "{line}");
    }

    fn finish(&mut self, what: &str) {
        let seconds = self.started.elapsed().as_secs_f64().max(0.001);
        let failed = if self.failures > 0 {
            format!(", {} failed", self.failures)
        } else {
            String::new()
        };
        say!(
            self.ctx,
            "{} file{}, {} {what} ({}/s){failed}",
            self.files,
            if self.files == 1 { "" } else { "s" },
            size::format(self.bytes),
            size::format((self.bytes as f64 / seconds) as u64)
        );
    }
}

fn to_system_time(local: NaiveDateTime) -> SystemTime {
    let seconds = time::to_utc(local).and_utc().timestamp();
    if seconds >= 0 {
        UNIX_EPOCH + Duration::from_secs(seconds as u64)
    } else {
        UNIX_EPOCH - Duration::from_secs(seconds.unsigned_abs())
    }
}

fn from_system_time(stamp: SystemTime) -> NaiveDateTime {
    time::from_utc(chrono::DateTime::<chrono::Utc>::from(stamp).naive_utc())
}

// get <target> [partition] <path> <dest>
pub fn get(args: &[String], ctx: &mut Context) -> Outcome {
    let a = Args::parse(args, &TargetOptions::values(&["max-unreadable"]))?;
    a.reject_unknown(&TargetOptions::known(&[
        "force",
        "quiet",
        "tolerate-read-errors",
        "max-unreadable",
    ]))?;
    let max_unreadable_run = super::backup::max_unreadable(&a)?;
    let spec = a.require(0, "target")?;
    let opts = TargetOptions::from_args(&a)?;
    let (partition, rest) = split_partition(a.positional.get(1..).unwrap_or_default());
    let [path, dest] = rest.as_slice() else {
        return Err(CliError::Usage(
            "usage: get <target> [partition] <path on drive> <destination> [--tolerate-read-errors [--max-unreadable SIZE]]".into(),
        ));
    };

    let mut session = Session::open_with(spec, partition.as_deref(), false, false, &opts)?;
    let vol = &mut session.volume;
    let source = vol.find(path)?.ok_or_else(|| not_found(path))?;
    let info = vol.info(source);
    let mut destination = Path::new(dest).to_path_buf();
    if destination.is_dir() && !info.is_root {
        destination.push(&info.name);
    }

    let tolerant = a.has("tolerate-read-errors");
    let manifest = bad_read_manifest_path(&destination);
    if tolerant && manifest.exists() {
        return Err(CliError::Usage(format!(
            "read-error report already exists: {}",
            manifest.display()
        )));
    }
    let mut issues = ReadIssues::new(max_unreadable_run);
    let mut stats = Stats::new(ctx, a.has("quiet"));
    copy_out(
        vol,
        source,
        &destination,
        a.has("force"),
        tolerant,
        &mut issues,
        &mut stats,
    )?;
    stats.finish("copied to this computer");
    if !issues.list.is_empty() {
        write_read_manifest(&manifest, &issues.list)?;
        say!(
            stats.ctx,
            "WARNING: {} unreadable range(s) were replaced with zeroes. Details: {}",
            issues.list.len(),
            manifest.display()
        );
    }
    Ok(i32::from(stats.failures > 0 || !issues.list.is_empty()))
}

fn copy_out(
    vol: &mut FatxVolume,
    node: NodeId,
    destination: &Path,
    force: bool,
    tolerant: bool,
    issues: &mut ReadIssues,
    stats: &mut Stats,
) -> Result<(), CliError> {
    let info = vol.info(node);
    if info.is_directory {
        // Copying a folder that leads back to one that was already copied would go on until the
        // name is too long for the PC, with the files in them copied again at every level.
        if info.first_cluster != 0 && !stats.folders_seen.insert(info.first_cluster) {
            stats.fail(&format!(
                "skipped {}, its entry leads back to a folder that was already copied. The volume is damaged, run fsck on it",
                info.path
            ));
            return Ok(());
        }
        fs::create_dir_all(destination)?;
        for child in vol.children(node)? {
            copy_out(
                vol,
                child.id,
                &destination.join(&child.name),
                force,
                tolerant,
                issues,
                stats,
            )?;
        }
        return Ok(());
    }

    if destination.exists() && !force {
        stats.fail(&format!(
            "skipped {}, it already exists (use --force to overwrite)",
            destination.display()
        ));
        return Ok(());
    }
    match write_local(vol, &info, destination, tolerant, issues) {
        Ok(()) => {
            stats.files += 1;
            stats.bytes += info.size;
            stats.note(&format!("  {}", info.path));
        }
        Err(CopyError::Local(err)) => stats.fail(&format!("couldn't copy {}: {err}", info.path)),
        Err(CopyError::Volume(err)) => return Err(err.into()),
        Err(CopyError::Verify(message)) => stats.fail(&format!("verification failed for {}: {message}", info.path)),
    }
    Ok(())
}

enum CopyError {
    Local(std::io::Error),
    Volume(Error),
    Verify(String),
}

fn write_local(
    vol: &mut FatxVolume,
    info: &NodeInfo,
    destination: &Path,
    tolerant: bool,
    issues: &mut ReadIssues,
) -> Result<(), CopyError> {
    let mut output = File::create(destination).map_err(CopyError::Local)?;
    let mut buffer = vec![0u8; CHUNK];
    let mut offset = 0u64;
    while offset < info.size {
        let count = (buffer.len() as u64).min(info.size - offset) as usize;
        match vol.read(info.id, offset, &mut buffer[..count]) {
            Ok(n) if n == count => {
                issues.readable();
                output.write_all(&buffer[..count]).map_err(CopyError::Local)?
            }
            Ok(n) if !tolerant => {
                return Err(CopyError::Volume(Error::Backup(format!(
                    "short read from {} at byte {} ({n} of {count} bytes)",
                    info.path, offset
                ))));
            }
            Err(err) if !tolerant => return Err(CopyError::Volume(err)),
            Ok(_) | Err(_) => {
                // a piece is a sector of the drive, and not 512 bytes whatever it has: on a drive
                // with 4096-byte sectors a bad sector would be asked for eight times, each one a
                // try at a drive that is already failing
                let sector = (vol.sector_size() as usize).max(512);
                let mut within = 0usize;
                while within < count {
                    let n = sector.min(count - within);
                    let mut sector_buf = vec![0u8; n];
                    match vol.read(info.id, offset + within as u64, &mut sector_buf) {
                        Ok(read) if read == n => {
                            issues.readable();
                            output.write_all(&sector_buf).map_err(CopyError::Local)?
                        }
                        Ok(read) => {
                            if read > 0 {
                                output.write_all(&sector_buf[..read]).map_err(CopyError::Local)?;
                            }
                            let missing = n - read;
                            output.write_all(&vec![0u8; missing]).map_err(CopyError::Local)?;
                            issues
                                .unreadable(
                                    &info.path,
                                    offset + within as u64 + read as u64,
                                    missing as u64,
                                    format!("short read: {read} of {n} bytes"),
                                )
                                .map_err(CopyError::Volume)?;
                        }
                        Err(err) => {
                            output.write_all(&vec![0u8; n]).map_err(CopyError::Local)?;
                            issues
                                .unreadable(&info.path, offset + within as u64, n as u64, err.to_string())
                                .map_err(CopyError::Volume)?;
                        }
                    }
                    within += n;
                }
            }
        }
        offset += count as u64;
    }
    output
        .set_modified(to_system_time(info.modified))
        .map_err(CopyError::Local)?;
    output.sync_all().map_err(CopyError::Local)?;
    Ok(())
}

#[derive(Clone)]
struct ReadIssue {
    path: String,
    offset: u64,
    length: u64,
    detail: String,
}

/// What couldn't be read while copying with `--tolerate-read-errors`. Sectors that follow each
/// other are one entry, and a long unreadable stretch in a row ends the copy: it is a cable that
/// came out or a drive that stopped answering, and going on asks for every sector of it.
struct ReadIssues {
    list: Vec<ReadIssue>,
    /// unreadable bytes in a row, across files
    run: u64,
    max_run: u64,
}

impl ReadIssues {
    fn new(max_run: u64) -> ReadIssues {
        ReadIssues {
            list: Vec::new(),
            run: 0,
            max_run,
        }
    }

    fn readable(&mut self) {
        self.run = 0;
    }

    fn unreadable(&mut self, path: &str, offset: u64, length: u64, detail: String) -> Result<(), Error> {
        match self.list.last_mut() {
            Some(last) if last.path == path && last.offset + last.length == offset && last.detail == detail => {
                last.length += length;
            }
            _ => self.list.push(ReadIssue {
                path: path.to_string(),
                offset,
                length,
                detail,
            }),
        }
        self.run += length;
        if self.run >= self.max_run {
            return Err(Error::Backup(format!(
                "{} in a row couldn't be read, up to byte {} of {path}. The drive has probably stopped answering (a loose cable or no power) or is badly damaged. Check the connection and try again. What was copied so far was left where it is, and is incomplete.",
                size::format(self.run),
                offset + length
            )));
        }
        Ok(())
    }
}

fn bad_read_manifest_path(destination: &Path) -> std::path::PathBuf {
    std::path::PathBuf::from(format!("{}.bad-sectors.txt", destination.display()))
}

fn write_read_manifest(path: &Path, issues: &[ReadIssue]) -> Result<(), CliError> {
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    writeln!(
        file,
        "INCOMPLETE COPY: unreadable FATX file ranges were replaced with zero bytes."
    )?;
    writeln!(
        file,
        "Do not treat this copy as complete. Check the original disk before restoring or reusing it."
    )?;
    for issue in issues {
        writeln!(
            file,
            "{}	0x{:X}	{}	{}",
            issue.path,
            issue.offset,
            issue.length,
            issue.detail.replace(['\r', '\n', '\t'], " ")
        )?;
    }
    file.sync_all()?;
    Ok(())
}

// put <target> [partition] <source> <path>
pub fn put(args: &[String], ctx: &mut Context) -> Outcome {
    let a = Args::parse(args, &TargetOptions::values(&[]))?;
    a.reject_unknown(&TargetOptions::known(&[
        "force",
        "quiet",
        "allow-pc-disk",
        "verify",
        "dry-run",
    ]))?;
    let spec = a.require(0, "target")?;
    let mut opts = TargetOptions::from_args(&a)?;
    let (partition, rest) = split_partition(a.positional.get(1..).unwrap_or_default());
    let [source, path] = rest.as_slice() else {
        return Err(CliError::Usage(
            "usage: put <target> [partition] <source> <folder on drive> [--verify] [--dry-run]".into(),
        ));
    };
    if !Path::new(source).exists() {
        return Err(CliError::Failed(format!("can't find \"{source}\"")));
    }

    if a.has("dry-run") {
        // A missing overlay is harmless for a dry run: it means the current base drive state.
        if opts.diff.as_ref().is_some_and(|p| !p.exists()) {
            opts.diff = None;
        }
        let mut session = Session::open_with(spec, partition.as_deref(), false, false, &opts)?;
        let mut report = PreflightReport::default();
        preflight_put(
            &mut session.volume,
            Path::new(source),
            path,
            a.has("force"),
            &mut report,
        )?;
        say!(ctx, "Dry run only: the target and changes file were not modified.");
        for line in &report.lines {
            say!(ctx, "  {line}");
        }
        say!(
            ctx,
            "{} planned item(s), {} warning(s), {} rejected/skipped item(s).",
            report.planned,
            report.warnings,
            report.failures
        );
        return Ok(i32::from(report.failures > 0));
    }

    let mut session = Session::open_with(spec, partition.as_deref(), true, a.has("allow-pc-disk"), &opts)?;
    opts.announce(ctx, true);
    let vol = &mut session.volume;

    let existing = vol.find(path)?.filter(|&id| vol.info(id).is_directory);
    let (parent, name) = match existing {
        Some(dir) => {
            let trimmed = source.trim_end_matches(['\\', '/']);
            let name = Path::new(trimmed)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            (dir, name)
        }
        None => {
            let parts = name::split_path(path);
            let Some((last, folders)) = parts.split_last() else {
                return Err(CliError::Usage("give a destination folder on the drive".into()));
            };
            (vol.create_directories(&folders.join("\\"))?, (*last).to_string())
        }
    };

    let mut stats = Stats::new(ctx, a.has("quiet"));
    copy_in(
        vol,
        parent,
        Path::new(source),
        &name,
        a.has("force"),
        a.has("verify"),
        &mut stats,
    )?;
    vol.flush()?;
    stats.finish("copied to the drive");
    let mut damaged = false;
    if a.has("verify") {
        // look at the drive again from scratch: a new volume that reads its FAT and folders
        // from the drive, after the system was asked to forget what it remembers of it
        let from_drive = session.device.drop_cache().unwrap_or(false);
        if from_drive {
            say!(
                stats.ctx,
                "Every successfully copied file was read back from the drive and checked with SHA-256."
            );
        } else {
            say!(
                stats.ctx,
                "Every successfully copied file was read back and checked with SHA-256. This system can't be told to forget what it remembers of the drive, so the read back may have come from memory and not from the drive itself."
            );
        }
        let mut fresh = scanner::open_partition(&session.device, &session.partition, false)?;
        let report = fresh.check(false, |_| {})?;
        say!(
            stats.ctx,
            "Checked the drive's structure again after copying: {} error(s), {} warning(s).",
            report.errors(),
            report.warnings()
        );
        if report.errors() > 0 {
            say_err!(
                stats.ctx,
                "The drive has structural errors after the copy. Run fsck on it before using it."
            );
            damaged = true;
        }
    }
    Ok(i32::from(stats.failures > 0 || damaged))
}

#[derive(Default)]
struct PreflightReport {
    lines: Vec<String>,
    planned: usize,
    warnings: usize,
    failures: usize,
}

fn preflight_put(
    vol: &mut FatxVolume,
    source: &Path,
    destination: &str,
    force: bool,
    report: &mut PreflightReport,
) -> Result<(), CliError> {
    let existing = vol.find(destination)?.filter(|&id| vol.info(id).is_directory);
    let (parent, name, parent_path) = if let Some(dir) = existing {
        let name = source
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        (Some(dir), name, destination.trim_end_matches('\\').to_string())
    } else {
        let parts = name::split_path(destination);
        let Some((last, folders)) = parts.split_last() else {
            return Err(CliError::Usage("give a destination folder on the drive".into()));
        };
        let mut current = Some(vol.root());
        let mut path = String::new();
        for part in folders {
            path.push('\\');
            path.push_str(part);
            if let Some(parent_id) = current {
                match vol.find_child(parent_id, part)? {
                    Some(child) if vol.info(child).is_directory => current = Some(child),
                    Some(_) => {
                        report.failures += 1;
                        report
                            .lines
                            .push(format!("REJECT  destination parent {path} is a file"));
                        return Ok(());
                    }
                    None => {
                        report.warnings += 1;
                        report.lines.push(format!("CREATE  destination folder {path}"));
                        current = None;
                    }
                }
            } else {
                report.warnings += 1;
                report.lines.push(format!("CREATE  destination folder {path}"));
            }
        }
        (
            current,
            (*last).to_string(),
            if path.is_empty() { "\\".to_string() } else { path },
        )
    };
    preflight_entry(vol, parent, source, &name, &parent_path, force, report)
}

fn preflight_entry(
    vol: &mut FatxVolume,
    parent: Option<NodeId>,
    source: &Path,
    raw_name: &str,
    parent_path: &str,
    force: bool,
    report: &mut PreflightReport,
) -> Result<(), CliError> {
    let metadata = fs::symlink_metadata(source)?;
    if metadata.file_type().is_symlink() {
        report.failures += 1;
        report
            .lines
            .push(format!("REJECT  {} (symbolic links are not copied)", source.display()));
        return Ok(());
    }
    let adjusted = vol.adjusted_name(raw_name).into_owned();
    let dest_path = if parent_path == "\\" {
        format!("\\{adjusted}")
    } else {
        format!("{}\\{adjusted}", parent_path.trim_end_matches('\\'))
    };
    if adjusted != raw_name {
        report.warnings += 1;
        report
            .lines
            .push(format!("SHORTEN {dest_path} (\"{raw_name}\" -> \"{adjusted}\")"));
    }
    if !name::is_valid(&adjusted) {
        report.failures += 1;
        report
            .lines
            .push(format!("REJECT  {dest_path} (name is not valid FATX)"));
        return Ok(());
    }

    let existing = match parent {
        Some(id) => vol.find_child(id, &adjusted)?,
        None => None,
    };
    let mut recurse_parent = None;
    if metadata.is_dir() {
        match existing {
            Some(id) if vol.info(id).is_directory => {
                let old_name = vol.info(id).name;
                if old_name != adjusted {
                    report.warnings += 1;
                    report.lines.push(format!(
                        "CASE    {dest_path} collides with existing folder \"{old_name}\" (FATX ignores case)"
                    ));
                } else {
                    report.lines.push(format!("MERGE   {dest_path}"));
                }
                recurse_parent = Some(id);
            }
            Some(_) => {
                report.failures += 1;
                report
                    .lines
                    .push(format!("REJECT  {dest_path} (a file already has that name)"));
                return Ok(());
            }
            None => {
                report.planned += 1;
                report.lines.push(format!("CREATE  folder {dest_path}"));
            }
        }
        let mut entries: Vec<_> = fs::read_dir(source)?.collect::<Result<_, _>>()?;
        entries.sort_by_key(|e| e.file_name());
        let mut seen = HashMap::<String, String>::new();
        for entry in entries {
            let child_name = entry.file_name().to_string_lossy().into_owned();
            let adjusted_child = vol.adjusted_name(&child_name).into_owned();
            let key = adjusted_child.to_lowercase();
            if let Some(previous) = seen.insert(key, child_name.clone()) {
                report.failures += 1;
                report.lines.push(format!(
                    "REJECT  {} (case-insensitive collision with {previous})",
                    entry.path().display()
                ));
                continue;
            }
            preflight_entry(
                vol,
                recurse_parent,
                &entry.path(),
                &child_name,
                &dest_path,
                force,
                report,
            )?;
        }
    } else {
        if metadata.len() > fatx::MAX_FILE_SIZE {
            report.failures += 1;
            report
                .lines
                .push(format!("REJECT  {dest_path} (file exceeds the FATX 4 GB limit)"));
            return Ok(());
        }
        match existing {
            Some(id) if vol.info(id).is_directory => {
                report.failures += 1;
                report
                    .lines
                    .push(format!("REJECT  {dest_path} (a folder already has that name)"));
            }
            Some(_) if !force => {
                report.failures += 1;
                report.lines.push(format!(
                    "SKIP    {dest_path} (already exists; use --force to overwrite)"
                ));
            }
            Some(id) => {
                let old_name = vol.info(id).name;
                if old_name != adjusted {
                    report.warnings += 1;
                    report.lines.push(format!(
                        "CASE    {dest_path} collides with existing file \"{old_name}\" (FATX ignores case)"
                    ));
                }
                report.planned += 1;
                report.lines.push(format!("OVERWRITE {dest_path}"));
            }
            None => {
                report.planned += 1;
                report
                    .lines
                    .push(format!("COPY    {dest_path} ({} bytes)", metadata.len()));
            }
        }
    }
    Ok(())
}

fn copy_in(
    vol: &mut FatxVolume,
    parent: NodeId,
    source: &Path,
    name: &str,
    force: bool,
    verify: bool,
    stats: &mut Stats,
) -> Result<(), CliError> {
    let metadata = fs::symlink_metadata(source)?;
    if metadata.file_type().is_symlink() {
        stats.fail(&format!("skipped {}, symbolic links are not copied", source.display()));
        return Ok(());
    }
    let adjusted = vol.adjusted_name(name).into_owned();
    if adjusted != name {
        stats.note(&format!(
            "  \"{name}\" is longer than 42 characters, stored as \"{adjusted}\""
        ));
    }
    let name = adjusted.as_str();
    if metadata.is_dir() {
        if !name::is_valid(name) {
            stats.fail(&format!(
                "skipped folder {}, \"{name}\" isn't a name FATX can store",
                source.display()
            ));
            return Ok(());
        }
        let dir = match vol.find_child(parent, name)? {
            Some(existing) => existing,
            None => match vol.create_directory(parent, name) {
                Ok(created) => created,
                Err(err) if is_space_problem(&err) => {
                    stats.fail(&format!("couldn't copy {}: {err}", source.display()));
                    return Ok(());
                }
                Err(err) => return Err(err.into()),
            },
        };
        if !vol.info(dir).is_directory {
            stats.fail(&format!(
                "skipped {}, a file with that name is in the way",
                source.display()
            ));
            return Ok(());
        }
        let mut entries: Vec<_> = fs::read_dir(source)?.collect::<Result<_, _>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let child_name = entry.file_name().to_string_lossy().into_owned();
            copy_in(vol, dir, &entry.path(), &child_name, force, verify, stats)?;
        }
        return Ok(());
    }

    if !name::is_valid(name) {
        stats.fail(&format!(
            "skipped {}, \"{name}\" isn't a name FATX can store (42 characters, letters, digits and basic punctuation)",
            source.display()
        ));
        return Ok(());
    }
    let meta = metadata;
    if meta.len() > fatx::MAX_FILE_SIZE {
        stats.fail(&format!(
            "skipped {}, FATX files can't be bigger than 4 GB",
            source.display()
        ));
        return Ok(());
    }

    match store_file(vol, parent, source, name, &meta, force, verify) {
        Ok(Stored::Done(path)) => {
            stats.files += 1;
            stats.bytes += meta.len();
            stats.note(&format!("  {path}"));
        }
        Ok(Stored::Skipped(why)) => stats.fail(&format!("skipped {}, {why}", source.display())),
        Err(CopyError::Volume(err)) if is_space_problem(&err) => {
            stats.fail(&format!("couldn't copy {}: {err}", source.display()));
        }
        Err(CopyError::Volume(err)) => return Err(err.into()),
        Err(CopyError::Local(err)) => stats.fail(&format!("couldn't read {}: {err}", source.display())),
        Err(CopyError::Verify(message)) => {
            stats.fail(&format!("verification failed for {}: {message}", source.display()))
        }
    }
    Ok(())
}

fn is_space_problem(err: &Error) -> bool {
    matches!(
        err.kind(),
        Some(ErrorKind::DiskFull | ErrorKind::DirectoryFull | ErrorKind::PathTooLong)
    )
}

enum Stored {
    Done(String),
    Skipped(String),
}

fn store_file(
    vol: &mut FatxVolume,
    parent: NodeId,
    source: &Path,
    name: &str,
    meta: &fs::Metadata,
    force: bool,
    verify: bool,
) -> Result<Stored, CopyError> {
    let volume = CopyError::Volume;
    let node = match vol.find_child(parent, name).map_err(volume)? {
        Some(existing) => {
            let info = vol.info(existing);
            if info.is_directory || !force {
                return Ok(Stored::Skipped(format!(
                    "{} already exists (use --force to overwrite files)",
                    info.path
                )));
            }
            vol.set_length(existing, 0).map_err(CopyError::Volume)?;
            existing
        }
        None => vol.create_file(parent, name).map_err(CopyError::Volume)?,
    };

    let mut input = File::open(source).map_err(CopyError::Local)?;
    let mut buffer = vec![0u8; CHUNK];
    let mut offset = 0u64;
    let mut source_hash = Sha256::new();
    while offset < meta.len() {
        let count = (buffer.len() as u64).min(meta.len() - offset) as usize;
        let n = input.read(&mut buffer[..count]).map_err(CopyError::Local)?;
        if n == 0 {
            return Err(CopyError::Local(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "source file became shorter while it was copied",
            )));
        }
        source_hash.update(&buffer[..n]);
        vol.write(node, offset, &buffer[..n]).map_err(CopyError::Volume)?;
        offset += n as u64;
    }
    let mut extra = [0u8; 1];
    if input.read(&mut extra).map_err(CopyError::Local)? != 0 {
        return Err(CopyError::Local(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "source file grew while it was copied",
        )));
    }
    if let Ok(modified) = meta.modified() {
        vol.set_times(node, None, Some(from_system_time(modified)), None)
            .map_err(CopyError::Volume)?;
    }
    vol.flush_node(node).map_err(CopyError::Volume)?;
    if verify {
        vol.flush().map_err(CopyError::Volume)?;
        // so that what is read next comes from the drive and not from the system's memory;
        // where that can't be done the check still runs, `put` says so at the end
        let _ = vol.drop_device_cache();
        let expected: [u8; 32] = source_hash.finalize().into();
        let actual = hash_volume_file(vol, node, meta.len()).map_err(CopyError::Volume)?;
        if actual != expected {
            return Err(CopyError::Verify(format!(
                "SHA-256 differs (source {}, drive {})",
                hex_hash(&expected),
                hex_hash(&actual)
            )));
        }
    }
    Ok(Stored::Done(vol.info(node).path))
}

fn hash_volume_file(vol: &mut FatxVolume, node: NodeId, length: u64) -> Result<[u8; 32], Error> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; CHUNK];
    let mut offset = 0u64;
    while offset < length {
        let count = (buffer.len() as u64).min(length - offset) as usize;
        let read = vol.read(node, offset, &mut buffer[..count])?;
        if read == 0 {
            return Err(Error::Backup("short read while verifying the copied file".into()));
        }
        hasher.update(&buffer[..read]);
        offset += read as u64;
    }
    Ok(hasher.finalize().into())
}

fn hex_hash(hash: &[u8; 32]) -> String {
    use std::fmt::Write;
    hash.iter().fold(String::with_capacity(64), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

pub fn mkdir(args: &[String], ctx: &mut Context) -> Outcome {
    let a = Args::parse(args, &TargetOptions::values(&[]))?;
    a.reject_unknown(&TargetOptions::known(&["allow-pc-disk"]))?;
    let spec = a.require(0, "target")?;
    let opts = TargetOptions::from_args(&a)?;
    let (partition, rest) = split_partition(a.positional.get(1..).unwrap_or_default());
    let [path] = rest.as_slice() else {
        return Err(CliError::Usage("usage: mkdir <target> [partition] <path>".into()));
    };

    let mut session = Session::open_with(spec, partition.as_deref(), true, a.has("allow-pc-disk"), &opts)?;
    opts.announce(ctx, true);
    session.volume.create_directories(path)?;
    session.volume.flush()?;
    Ok(0)
}

pub fn rm(args: &[String], ctx: &mut Context) -> Outcome {
    let a = Args::parse(args, &TargetOptions::values(&[]))?;
    a.reject_unknown(&TargetOptions::known(&["recursive", "allow-pc-disk"]))?;
    let spec = a.require(0, "target")?;
    let opts = TargetOptions::from_args(&a)?;
    let (partition, rest) = split_partition(a.positional.get(1..).unwrap_or_default());
    let [path] = rest.as_slice() else {
        return Err(CliError::Usage("usage: rm <target> [partition] <path> [-r]".into()));
    };

    let mut session = Session::open_with(spec, partition.as_deref(), true, a.has("allow-pc-disk"), &opts)?;
    opts.announce(ctx, true);
    let vol = &mut session.volume;
    let node = vol.find(path)?.ok_or_else(|| not_found(path))?;
    let info = vol.info(node);
    if info.is_root {
        return Err(CliError::Usage(
            "that's the whole partition, use format if you want to wipe it".into(),
        ));
    }
    if info.is_directory && !a.has("recursive") && !vol.children(node)?.is_empty() {
        return Err(CliError::Usage(format!(
            "{} isn't empty, add -r to remove it and everything in it",
            info.path
        )));
    }

    let count = delete_tree(vol, node)?;
    vol.flush()?;
    say!(ctx, "removed {count} item{}", if count == 1 { "" } else { "s" });
    Ok(0)
}

/// Deletes a folder and everything in it, children first. What is to be deleted is all looked at
/// before any of it is, so that a folder that leads back to one above it, which deleting would
/// free the clusters of, is found while nothing has changed.
fn delete_tree(vol: &mut FatxVolume, node: NodeId) -> Result<u64, CliError> {
    fn collect(
        vol: &mut FatxVolume,
        node: NodeId,
        order: &mut Vec<NodeId>,
        seen: &mut HashSet<u32>,
    ) -> Result<(), CliError> {
        let info = vol.info(node);
        if info.is_directory {
            if info.first_cluster != 0 && !seen.insert(info.first_cluster) {
                return Err(CliError::Failed(format!(
                    "{} leads back to a folder that is being deleted, so the volume is damaged. Nothing was deleted, run fsck on it",
                    info.path
                )));
            }
            for child in vol.children(node)? {
                collect(vol, child.id, order, seen)?;
            }
        }
        order.push(node);
        Ok(())
    }
    let mut order = Vec::new();
    collect(vol, node, &mut order, &mut HashSet::new())?;
    for id in &order {
        vol.delete(*id)?;
    }
    Ok(order.len() as u64)
}

pub fn mv(args: &[String], ctx: &mut Context) -> Outcome {
    let a = Args::parse(args, &TargetOptions::values(&[]))?;
    a.reject_unknown(&TargetOptions::known(&["force", "allow-pc-disk"]))?;
    let spec = a.require(0, "target")?;
    let opts = TargetOptions::from_args(&a)?;
    let (partition, rest) = split_partition(a.positional.get(1..).unwrap_or_default());
    let [from, to] = rest.as_slice() else {
        return Err(CliError::Usage("usage: mv <target> [partition] <from> <to>".into()));
    };

    let mut session = Session::open_with(spec, partition.as_deref(), true, a.has("allow-pc-disk"), &opts)?;
    opts.announce(ctx, true);
    let vol = &mut session.volume;
    let node = vol.find(from)?.ok_or_else(|| not_found(from))?;
    let force = a.has("force");

    match vol.find(to)? {
        Some(target) if target != node && vol.info(target).is_directory => {
            let keep_name = vol.info(node).name;
            vol.rename(node, target, &keep_name, force)?;
        }
        _ => {
            let parts = name::split_path(to);
            let Some((last, folders)) = parts.split_last() else {
                return Err(CliError::Usage("give a new name or folder".into()));
            };
            let parent = vol
                .find(&folders.join("\\"))?
                .ok_or_else(|| CliError::Failed("the destination folder doesn't exist".into()))?;
            vol.rename(node, parent, last, force)?;
        }
    }
    vol.flush()?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sectors_that_follow_each_other_are_one_issue() {
        let mut issues = ReadIssues::new(u64::MAX);
        for i in 0..4 {
            issues.unreadable("\\a.bin", 512 * i, 512, "i/o error".into()).unwrap();
        }
        // another file, another place in the file, another reason: separate entries
        issues.unreadable("\\b.bin", 2048, 512, "i/o error".into()).unwrap();
        issues.unreadable("\\b.bin", 8192, 512, "i/o error".into()).unwrap();
        issues.unreadable("\\b.bin", 8704, 512, "short read".into()).unwrap();
        let found: Vec<_> = issues
            .list
            .iter()
            .map(|i| (i.path.as_str(), i.offset, i.length))
            .collect();
        assert_eq!(
            found,
            [
                ("\\a.bin", 0, 2048),
                ("\\b.bin", 2048, 512),
                ("\\b.bin", 8192, 512),
                ("\\b.bin", 8704, 512)
            ]
        );
    }

    #[test]
    fn a_long_unreadable_stretch_in_a_row_ends_the_copy_and_a_readable_sector_starts_it_over() {
        let mut issues = ReadIssues::new(2048);
        issues.unreadable("\\a.bin", 0, 1024, "x".into()).unwrap();
        issues.readable();
        issues.unreadable("\\a.bin", 2048, 1024, "x".into()).unwrap();
        // across the next file as well, nothing readable in between
        let err = issues
            .unreadable("\\b.bin", 0, 1024, "x".into())
            .unwrap_err()
            .to_string();
        assert!(err.contains("in a row") && err.contains("\\b.bin"), "{err}");
    }

    // ---- folders that lead back to ones above them ----

    use crate::testing::looped_volume;

    #[test]
    fn deleting_a_folder_that_leads_back_to_one_above_it_deletes_nothing() {
        let mut volume = looped_volume();
        let a = volume.find("\\A").unwrap().unwrap();
        let err = delete_tree(&mut volume, a).unwrap_err();
        assert!(format!("{err}").contains("leads back"), "{err}");
        assert!(volume.find("\\A").unwrap().is_some());
        assert!(volume.find("\\A\\f.txt").unwrap().is_some());
    }

    #[test]
    fn a_folder_that_leads_nowhere_back_is_deleted_with_what_is_in_it() {
        let mut volume = looped_volume();
        let root = volume.root();
        let x = volume.create_directory(root, "X").unwrap();
        let y = volume.create_directory(x, "Y").unwrap();
        let file = volume.create_file(y, "z.txt").unwrap();
        volume.write(file, 0, b"z").unwrap();
        assert_eq!(delete_tree(&mut volume, x).unwrap(), 3);
        assert!(volume.find("\\X").unwrap().is_none());
    }
}
