use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use fx_core::backup::{self, BackupOptions};
use fx_core::copy::Cancel;
use fx_core::device::{Device, SliceDevice};
use fx_core::fatx::{FatxVolume, NodeId, NodeInfo};
use fx_core::overlay::{AppliedState, OverlayDevice};
use fx_core::size;
use fx_core::xbox360::scanner;
use sha2::{Digest, Sha256};

use super::{ConsoleProgress, confirm};
use crate::args::Args;
use crate::target::{Target, TargetOptions, pick};
use crate::{CliError, Context, Outcome, say};

pub fn run(args: &[String], ctx: &mut Context) -> Outcome {
    let Some(action) = args.first().map(String::as_str) else {
        return Err(CliError::Usage(
            "usage: diff list <target> --diff FILE [partition] | diff apply <target> FILE BACKUP | diff discard FILE [--yes]".into(),
        ));
    };
    match action {
        "list" | "show" => list(&args[1..], ctx),
        "apply" => apply(&args[1..], ctx),
        "discard" | "drop" => discard(&args[1..], ctx),
        _ => Err(CliError::Usage(format!("unknown diff action \"{action}\""))),
    }
}

fn list(args: &[String], ctx: &mut Context) -> Outcome {
    let a = Args::parse(args, &TargetOptions::values(&[]))?;
    a.reject_unknown(&TargetOptions::known(&[]))?;
    let spec = a.require(0, "target")?;
    let options = TargetOptions::from_args(&a)?;
    let diff_path = options
        .diff
        .as_deref()
        .ok_or_else(|| CliError::Usage("diff list needs --diff FILE".into()))?;
    let (partition_name, _) = crate::target::split_partition(a.positional.get(1..).unwrap_or_default());

    // FXDIFF files are bound to the whole raw device. Build the overlay before applying an
    // optional --offset/--size slice, mirroring Target::open_with without wrapping it twice.
    let mut target = Target::open(spec, false, false)?;
    let base_full: Device = target.device.clone();
    let overlay = target_overlay(&target, diff_path)?;
    // a drive that an interrupted attempt to apply these changes left half way is fine here
    let state = overlay
        .verify_base_for_apply()
        .map_err(|e| CliError::Failed(format!("changes file is stale: {e}")))?;
    let changed_blocks = overlay.changed_count();
    let changed_bytes = overlay.changed_bytes();
    let drive_lines = drive_lines(&overlay, &state);
    let overlay_full: Device = std::sync::Arc::new(overlay);
    let (base_device, overlay_device) = device_views(base_full, overlay_full, &options, &mut target.description)?;
    target.device = base_device;
    let overlay_scan = scanner::scan(overlay_device.as_ref())?;
    let partition = pick(&overlay_scan, partition_name.as_deref())?;

    let base_scan = scanner::scan(target.device.as_ref())?;
    let base_partition = pick(&base_scan, Some(partition.id()))?;
    let mut before = scanner::open_partition(&target.device, &base_partition, false)?;
    let mut after = scanner::open_partition(&overlay_device, &partition, false)?;
    // every file is read on both sides, which is the only way to be sure of what differs, so a
    // big drive takes a while and it can be stopped
    let old = collect_tree(&mut before, &ctx.cancel)?;
    let new = collect_tree(&mut after, &ctx.cancel)?;

    let mut changes = Vec::new();
    for (key, current) in &new {
        match old.get(key) {
            None => changes.push(("+", current.info.path.clone(), current.info.is_directory)),
            Some(previous) => {
                if snapshots_differ(previous, current) {
                    changes.push(("~", current.info.path.clone(), current.info.is_directory));
                }
            }
        }
    }
    for (key, previous) in &old {
        if !new.contains_key(key) {
            changes.push(("-", previous.info.path.clone(), previous.info.is_directory));
        }
    }
    changes.sort_by_key(|a| a.1.to_lowercase());

    say!(ctx, "Changes in {} for {}:", diff_path.display(), partition.name());
    for line in &drive_lines {
        say!(ctx, "  {line}");
    }
    if changes.is_empty() {
        say!(ctx, "  No file or folder changes found.");
    } else {
        for (mark, path, is_dir) in &changes {
            say!(ctx, "  {mark} {}{}", path, if *is_dir { "\\" } else { "" });
        }
        say!(ctx, "{} changed entries.", changes.len());
    }
    say!(
        ctx,
        "{} overlay blocks (about {} touched bytes).",
        changed_blocks,
        size::format(changed_bytes)
    );
    Ok(0)
}

struct Snapshot {
    info: NodeInfo,
    content_hash: Option<[u8; 32]>,
}

fn collect_tree(volume: &mut FatxVolume, cancel: &Cancel) -> Result<BTreeMap<String, Snapshot>, CliError> {
    fn descend(
        volume: &mut FatxVolume,
        parent: NodeId,
        result: &mut BTreeMap<String, Snapshot>,
        depth: usize,
        seen: &mut HashSet<u32>,
        cancel: &Cancel,
    ) -> Result<(), CliError> {
        if depth > 256 {
            return Err(CliError::Failed("directory nesting exceeds the supported limit".into()));
        }
        for info in volume.children(parent)? {
            cancel.check()?;
            // a folder whose entry points at the cluster of one that was already looked at is
            // damage, and going into it would hash the same files again at every level
            if info.is_directory && info.first_cluster != 0 && !seen.insert(info.first_cluster) {
                return Err(CliError::Failed(format!(
                    "{} leads back to a folder that was already looked at, so the volume is damaged. Run fsck on it first",
                    info.path
                )));
            }
            let key = info.path.to_lowercase();
            let content_hash = if info.is_directory {
                None
            } else {
                Some(hash_file(volume, &info, cancel)?)
            };
            let id = info.id;
            let is_dir = info.is_directory;
            result.insert(key, Snapshot { info, content_hash });
            if is_dir {
                descend(volume, id, result, depth + 1, seen, cancel)?;
            }
        }
        Ok(())
    }
    let mut result = BTreeMap::new();
    let mut seen = HashSet::new();
    seen.insert(volume.info(volume.root()).first_cluster);
    descend(volume, volume.root(), &mut result, 0, &mut seen, cancel)?;
    Ok(result)
}

fn hash_file(volume: &mut FatxVolume, info: &NodeInfo, cancel: &Cancel) -> Result<[u8; 32], CliError> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    let mut offset = 0u64;
    while offset < info.size {
        cancel.check()?;
        let count = (buffer.len() as u64).min(info.size - offset) as usize;
        let read = volume.read(info.id, offset, &mut buffer[..count])?;
        if read == 0 {
            return Err(CliError::Failed(format!("short read while comparing {}", info.path)));
        }
        hasher.update(&buffer[..read]);
        offset += read as u64;
    }
    Ok(hasher.finalize().into())
}

fn snapshots_differ(a: &Snapshot, b: &Snapshot) -> bool {
    a.info.path != b.info.path
        || a.info.name != b.info.name
        || a.info.is_directory != b.info.is_directory
        || a.info.size != b.info.size
        || a.info.attributes != b.info.attributes
        || a.info.modified != b.info.modified
        || a.content_hash != b.content_hash
}

/// What a changes file says about the drive it was made for. When that is described differently
/// from the drive it is used with (another port or adapter, a copy of it, an image that was
/// moved) it says so: the contents matched, which is why it was opened at all, but the person
/// should see it before something is written.
fn drive_lines(overlay: &OverlayDevice, state: &AppliedState) -> Vec<String> {
    let mut lines = match overlay.made_for() {
        Some(made_for) if overlay.connected_differently() => vec![
            format!("Made for: {made_for}"),
            format!("Used with: {}", overlay.connected_as()),
            "Described differently (another port or adapter, a copy of the drive, or an image that was moved), but what is stored on it matches. Every block is checked again before anything is written.".to_string(),
        ],
        Some(made_for) => vec![format!("Made for: {made_for}")],
        None => Vec::new(),
    };
    if state.applied > 0 {
        lines.push(format!(
            "{} of {} blocks are already written to the drive: an earlier attempt to apply these changes was interrupted. `diff apply` goes on from there.",
            state.applied, state.total
        ));
    }
    lines
}

fn target_overlay(target: &Target, path: &Path) -> Result<OverlayDevice, CliError> {
    OverlayDevice::open_read_only_with_drive(target.device.clone(), path, &target.identity())
        .map_err(|e| CliError::Failed(format!("can't use {} for the changes: {e}", path.display())))
}

/// Apply an optional partition slice to the base and overlay only after the changes file has
/// been authenticated against the full raw disk/image.
fn device_views(
    base_full: Device,
    overlay_full: Device,
    options: &TargetOptions,
    description: &mut String,
) -> Result<(Device, Device), CliError> {
    if options.offset.is_none() && options.size.is_none() {
        return Ok((base_full, overlay_full));
    }
    let total = base_full.len();
    let start = options.offset.unwrap_or(0);
    if start >= total {
        return Err(CliError::Usage(format!(
            "--offset 0x{start:X} is past the end of {description} ({total} bytes)"
        )));
    }
    let length = options.size.unwrap_or(total - start);
    if start.checked_add(length).is_none_or(|end| end > total) {
        return Err(CliError::Usage(format!(
            "--offset 0x{start:X} and --size {length} don't fit in {description} ({total} bytes)"
        )));
    }
    let slice_length = length / 512 * 512;
    let base_slice: Device = std::sync::Arc::new(SliceDevice::new(base_full, start, slice_length, false)?);
    let overlay_slice: Device = std::sync::Arc::new(SliceDevice::new(overlay_full, start, slice_length, false)?);
    if !FatxVolume::has_signature(base_slice.as_ref()) {
        return Err(CliError::Failed(format!(
            "there's no XTAF or FATX signature at 0x{start:X}"
        )));
    }
    *description = format!("{} (partition at 0x{start:X})", description.as_str());
    Ok((base_slice, overlay_slice))
}

fn discard(args: &[String], ctx: &mut Context) -> Outcome {
    let a = Args::parse(args, &[])?;
    a.reject_unknown(&["yes"])?;
    let file = Path::new(a.require(0, "changes file")?);
    if !file.is_file() {
        return Err(CliError::Usage(format!("can't find changes file {}", file.display())));
    }
    let metadata = fs::metadata(file)?;
    if metadata.len() < 4096 {
        return Err(CliError::Usage(format!(
            "{} is too small to be a freeXplorer changes file",
            file.display()
        )));
    }
    let mut header = [0u8; 8];
    File::open(file)?.read_exact(&mut header)?;
    if &header != b"FXDIFF01" && &header != b"FXDIFF02" {
        return Err(CliError::Usage(format!(
            "{} is not a recognized freeXplorer changes file; it was not deleted",
            file.display()
        )));
    }
    if !a.has("yes") {
        say!(
            ctx,
            "Delete {} and all its simulated changes? Type yes to confirm:",
            file.display()
        );
        let mut line = String::new();
        if ctx.input.read_line(&mut line)? == 0 || !line.trim().eq_ignore_ascii_case("yes") {
            say!(ctx, "Not confirmed; the changes file was kept.");
            return Ok(1);
        }
    }
    fs::remove_file(file)?;
    say!(ctx, "Discarded {}.", file.display());
    Ok(0)
}

fn apply(args: &[String], ctx: &mut Context) -> Outcome {
    let a = Args::parse(args, &TargetOptions::values(&["confirm"]))?;
    a.reject_unknown(&TargetOptions::known(&["confirm", "yes"]))?;
    let target_options = TargetOptions::from_args(&a)?;
    if target_options.diff.is_some() || target_options.cutname {
        return Err(CliError::Usage(
            "diff apply uses the changes file as its input; --diff and --cutname are not applicable".into(),
        ));
    }
    if target_options.offset.is_some() || target_options.size.is_some() {
        return Err(CliError::Usage(
            "diff apply always targets the complete device recorded in the changes file; --offset and --size are not supported".into(),
        ));
    }
    let spec = a.require(0, "target disk or image")?;
    let changes_path = Path::new(a.require(1, "changes file")?);
    let backup_path = Path::new(a.require(2, "pre-apply backup file")?);
    if !changes_path.is_file() {
        return Err(CliError::Usage(format!(
            "can't find changes file {}",
            changes_path.display()
        )));
    }
    if backup_path.exists() {
        return Err(CliError::Usage(format!(
            "backup destination {} already exists",
            backup_path.display()
        )));
    }
    for sidecar in [
        backup::checksum_path(backup_path),
        backup::bad_sectors_path(backup_path),
    ] {
        if sidecar.exists() {
            return Err(CliError::Usage(format!(
                "backup sidecar {} already exists",
                sidecar.display()
            )));
        }
    }
    let changes_full = fs::canonicalize(changes_path)?;
    let backup_absolute = std::path::absolute(backup_path)?;
    let checksum_absolute = std::path::absolute(backup::checksum_path(backup_path))?;
    if changes_full == backup_absolute || changes_full == checksum_absolute {
        return Err(CliError::Usage(
            "the backup path or its checksum cannot be the changes file".into(),
        ));
    }

    // Open writable first so system disks and disks with mounted volumes are rejected before
    // making a backup or writing anything. No --allow-pc-disk override exists for diff apply.
    let mut target = Target::open(spec, true, false)?;
    let overlay = target_overlay(&target, changes_path)?;
    if overlay.changed_count() == 0 {
        return Err(CliError::Usage("the changes file contains no modified blocks".into()));
    }
    // blocks an interrupted attempt already wrote are fine, anything else is not
    let state = overlay
        .verify_base_for_apply()
        .map_err(|e| CliError::Failed(format!("refusing to apply stale changes: {e}")))?;
    for line in drive_lines(&overlay, &state) {
        say!(ctx, "{line}");
    }
    if state.is_fully_applied() {
        say!(
            ctx,
            "Everything in this changes file is on the target already. There is nothing to apply, and the file can be discarded."
        );
        return Ok(0);
    }

    let (changed_count, changed_bytes) = (overlay.changed_count(), overlay.changed_bytes());
    let overlay_full: Device = std::sync::Arc::new(overlay);
    let (live_view, overlay_device) = device_views(
        target.device.clone(),
        overlay_full,
        &target_options,
        &mut target.description,
    )?;
    let overlay_scan = scanner::scan(overlay_device.as_ref())?;
    let mut usable = 0usize;
    for partition in overlay_scan.partitions.iter().filter(|p| p.can_mount()) {
        usable += 1;
        let mut volume = scanner::open_partition(&overlay_device, partition, false)?;
        let report = volume.check(false, |_| {})?;
        if report.errors() > 0 {
            return Err(CliError::Failed(format!(
                "refusing to apply: fsck found {} structural error(s) in {} as seen through the changes file",
                report.errors(),
                partition.name()
            )));
        }
    }
    if usable == 0 {
        return Err(CliError::Failed(
            "no valid FATX partitions were found in the target/changes file".into(),
        ));
    }

    say!(
        ctx,
        "Target: {}, {}",
        target.description,
        size::format(target.device.len())
    );
    say!(
        ctx,
        "Changes: {} blocks ({} max touched bytes).",
        changed_count,
        size::format(changed_bytes)
    );
    if state.applied > 0 {
        say!(
            ctx,
            "This continues where the interrupted attempt stopped. The backup below is of the target as it is now. If you still have the one from the first attempt, keep it too: it holds the drive as it was."
        );
    }
    say!(
        ctx,
        "A verified full-disk backup will be created at {}.",
        backup_absolute.display()
    );
    say!(
        ctx,
        "Keep that backup on a different physical drive. Do not unplug the Xbox drive during application or verification."
    );
    if !confirm(ctx, &target, a.get("confirm"), a.has("yes")) {
        say!(ctx, "Not confirmed; no backup or disk changes were made.");
        return Ok(1);
    }

    let backup_check = backup::check_destination(backup_path, target.device.len(), fx_platform::destination_info);
    if let Some(problem) = backup_check.problem {
        return Err(CliError::Usage(problem));
    }
    if let Some(warning) = backup_check.warning.as_deref() {
        say!(ctx, "Backup destination warning: {warning}");
    }
    let cancel = ctx.cancel.clone();
    let backup_result = backup::create(
        target.device.as_ref(),
        backup_path,
        &BackupOptions {
            verify: true,
            sparse: backup_check.sparse,
            tolerate_read_errors: false,
            ..BackupOptions::default()
        },
        &mut ConsoleProgress::new(ctx),
        &cancel,
    )?;
    say!(
        ctx,
        "Pre-apply backup saved and verified: {}",
        backup_result.path.display()
    );
    say!(ctx, "Backup SHA-256: {}", backup_result.sha256);

    // Do not trust the earlier preflight alone: re-read the baseline after the backup.
    let overlay = target_overlay(&target, changes_path)?;
    overlay.verify_base_for_apply().map_err(|e| CliError::Failed(format!(
        "the target changed while the backup was being made; nothing from the changes file was applied. Keep the backup at {}. {e}",
        backup_result.path.display()
    )))?;
    let bytes_written = match overlay.apply_to(target.device.as_ref()) {
        Ok(n) => n,
        Err(err) => {
            return Err(CliError::Failed(format!(
                "applying the changes failed after a possible partial write. Do not use the drive until it has been checked. Applying the same changes file again goes on from where this stopped, and it is also safe to restore the verified pre-apply backup, which is {}. Error: {err}",
                backup_result.path.display()
            )));
        }
    };
    say!(
        ctx,
        "Applied {} to the target. Running fsck on the physical target...",
        size::format(bytes_written)
    );
    // look at the drive itself, not at what the system remembers of what was just written
    target.device.flush().map_err(|err| CliError::Failed(format!(
        "the changes were written but the target didn't confirm them reaching the drive. Do not use it. The verified pre-apply backup is {}. Error: {err}",
        backup_result.path.display()
    )))?;
    if !target.device.drop_cache().unwrap_or(false) {
        say!(
            ctx,
            "This system can't be told to forget what it remembers of the drive, so the check below may be answered from memory."
        );
    }

    let live_scan = scanner::scan(live_view.as_ref()).map_err(|err| CliError::Failed(format!(
        "changes were written, but the target could not be scanned afterwards. Do not use it. The verified pre-apply backup is {}. Error: {err}",
        backup_result.path.display()
    )))?;
    let mut structural_errors = 0usize;
    let mut live_usable = 0usize;
    for partition in live_scan.partitions.iter().filter(|p| p.can_mount()) {
        live_usable += 1;
        let mut volume = scanner::open_partition(&live_view, partition, false).map_err(|err| CliError::Failed(format!(
            "changes were written, but {} could not be opened for post-apply fsck. Do not use the target. The verified pre-apply backup is {}. Error: {err}",
            partition.name(), backup_result.path.display()
        )))?;
        let report = volume.check(false, |_| {}).map_err(|err| CliError::Failed(format!(
            "changes were written, but post-apply fsck could not finish for {}. Do not use the target. The verified pre-apply backup is {}. Error: {err}",
            partition.name(), backup_result.path.display()
        )))?;
        structural_errors += report.errors();
        say!(
            ctx,
            "  {}: {} error(s), {} warning(s)",
            partition.name(),
            report.errors(),
            report.warnings()
        );
    }
    if live_usable == 0 {
        return Err(CliError::Failed(format!(
            "changes were written, but no valid FATX partition was found afterwards. Do not use the target. Restore the verified pre-apply backup from {} to {}.",
            backup_result.path.display(),
            spec
        )));
    }
    if structural_errors > 0 {
        return Err(CliError::Failed(format!(
            "changes were written, but post-apply fsck found {structural_errors} structural error(s). Do not use the drive. Restore the verified pre-apply backup with: freexplorer-rs restore \"{}\" \"{}\"",
            backup_result.path.display(),
            spec
        )));
    }
    say!(
        ctx,
        "Applied and checked successfully. The changes file was kept at {}.",
        changes_full.display()
    );
    say!(ctx, "Pre-apply backup: {}", backup_result.path.display());
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::looped_volume;

    #[test]
    fn a_folder_that_leads_back_to_one_above_it_ends_the_listing_with_an_error() {
        let mut volume = looped_volume();
        let err = collect_tree(&mut volume, &Cancel::new()).err().unwrap();
        assert!(format!("{err}").contains("leads back"), "{err}");
    }
}
