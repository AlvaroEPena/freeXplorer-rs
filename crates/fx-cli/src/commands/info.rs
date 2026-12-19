use fx_core::fatx::{Flavor, FsckReport, Proposal, ProposalKind, Repairs, Severity};
use fx_core::size;
use fx_core::xbox360::scanner::{self, DetectedPartition, DriveKind};

use super::read_line;
use crate::args::Args;
use crate::target::{Session, Target, TargetOptions, describe, split_partition};
use crate::{CliError, Context, Outcome, say};

pub fn list(args: &[String], ctx: &mut Context) -> Outcome {
    let a = Args::parse(args, &[])?;
    a.reject_unknown(&["scan"])?;

    let disks = fx_platform::list_disks();
    if disks.is_empty() {
        say!(ctx, "No physical disks found.");
        return Ok(0);
    }

    let elevated = fx_platform::is_elevated();
    for d in &disks {
        let note = if d.is_system {
            "  [system disk]"
        } else if d.has_volumes {
            "  [has file systems mounted]"
        } else {
            ""
        };
        say!(ctx, "{}", disk_line(d, note));
        if let Some(hint) = d.sectors_hint() {
            say!(ctx, "        {hint}");
        }

        if a.has("scan") && elevated && !d.is_system {
            match fx_platform::open_disk(d, false)
                .map_err(Into::into)
                .and_then(|dev| scanner::scan(dev.as_ref()))
            {
                Ok(scan) => say!(ctx, "        {}", describe(scan.kind)),
                Err(err) => say!(ctx, "        couldn't read it: {err}"),
            }
        }
    }
    if a.has("scan") && !elevated {
        say!(
            ctx,
            "\nRun this from an administrator prompt (or with sudo) to look inside the disks."
        );
    } else if !a.has("scan") {
        say!(
            ctx,
            "\nUse \"info disk:N\" to see what's on one, from an administrator prompt (or with sudo)."
        );
    }
    Ok(0)
}

/// A line of `list`: what the disk is, how it is addressed, and the notes about it.
fn disk_line(d: &fx_platform::DiskInfo, note: &str) -> String {
    format!("disk:{:<3} {}  {}{note}", d.id, d.display(), d.sectors_text())
}

pub fn info(args: &[String], ctx: &mut Context) -> Outcome {
    let a = Args::parse(args, &TargetOptions::values(&[]))?;
    a.reject_unknown(&TargetOptions::known(&["usage", "find-volumes"]))?;
    let spec = a.require(0, "target (disk:N, an image file or a USB drive's folder)")?;
    let opts = TargetOptions::from_args(&a)?;

    let target = Target::open_with(spec, false, false, &opts)?;
    let scan = scanner::scan(target.device.as_ref())?;

    say!(ctx, "{}", target.description);
    if let Some(disk) = &target.disk {
        say!(ctx, "  {}", disk.sectors_text());
        if let Some(hint) = disk.sectors_hint() {
            say!(ctx, "  {hint}");
        }
    }
    say!(
        ctx,
        "  {}, {} visible to the console{}",
        describe(scan.kind),
        size::format(scan.visible_length),
        if scan.has_security_sector {
            ", security sector present"
        } else {
            ""
        }
    );
    say!(ctx);

    if a.has("find-volumes") {
        find_volumes(ctx, &target)?;
    }

    if scan.partitions.is_empty() || (target.usb && scan.kind == DriveKind::Unknown) {
        if target.usb {
            say!(
                ctx,
                "  No volume is where a console puts one on a USB drive. If the drive has any, \"info --find-volumes\" shows where they are."
            );
        } else {
            say!(
                ctx,
                "  Nothing recognisable here. If this is a blank drive, \"format\" can lay out the Xbox 360 partitions."
            );
        }
        return Ok(0);
    }

    say!(
        ctx,
        "  {:<10} {:<22} {:<14} {:<10} state",
        "id",
        "name",
        "offset",
        "size"
    );
    for p in &scan.partitions {
        let state = state_of(&target, p, a.has("usage"));
        say!(
            ctx,
            "  {:<10} {:<22} {:<14} {:<10} {}",
            p.id(),
            p.name(),
            format!("0x{:X}", p.offset()),
            size::format(p.length()),
            state
        );
    }
    Ok(0)
}

/// Says where every volume signature on the drive is. It reads all of the drive.
fn find_volumes(ctx: &mut Context, target: &Target) -> Outcome {
    say!(
        ctx,
        "Looking for volumes in all of {} (this reads all of it)...",
        size::format(target.device.len())
    );
    let found = scanner::find_volumes(target.device.as_ref(), |_, _| {})?;
    if found.is_empty() {
        say!(ctx, "  No XTAF or FATX signature anywhere.");
    }
    for (offset, flavor) in &found {
        let kind = if *flavor == Flavor::Xbox360 { "XTAF" } else { "FATX" };
        say!(ctx, "  0x{offset:<10X} {kind}");
    }
    say!(ctx);
    Ok(0)
}

fn state_of(target: &Target, p: &DetectedPartition, with_usage: bool) -> String {
    if !p.spec.is_fatx() {
        return "console cache, not FATX".into();
    }
    if !p.can_mount() {
        return "empty or not formatted".into();
    }
    let described = (|| -> fx_core::Result<String> {
        let mut vol = scanner::open_partition(&target.device, p, false)?;
        let kind = if vol.flavor() == Flavor::Xbox360 {
            "XTAF"
        } else {
            "FATX"
        };
        let mut text = format!(
            "{kind}, {} KB clusters, FAT{}",
            vol.cluster_size() / 1024,
            vol.geometry().fat_entry_size * 8
        );
        if let Some(label) = vol.label()?.filter(|l| !l.is_empty()) {
            text += &format!(", \"{label}\"");
        }
        if with_usage {
            vol.scan_free_space(|_| {})?;
            text += &format!(
                ", {} used of {}",
                size::format(vol.total_bytes() - vol.free_bytes()),
                size::format(vol.total_bytes())
            );
        }
        Ok(text)
    })();
    described.unwrap_or_else(|err| format!("looks damaged ({err})"))
}

/// How the questions of a repair get answered.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Answers {
    /// by asking
    Ask,
    /// yes to everything, except releasing leaked clusters
    Yes,
    /// no to everything, which shows what would be asked
    No,
    /// yes to what is safe to say yes to, and nothing else
    Auto,
}

impl Answers {
    fn from_args(a: &Args, fix: bool) -> Result<Answers, CliError> {
        let given: Vec<(&str, Answers)> = [("yes", Answers::Yes), ("no", Answers::No), ("auto", Answers::Auto)]
            .into_iter()
            .filter(|(name, _)| a.has(name))
            .collect();
        match given.as_slice() {
            [] => Ok(Answers::Ask),
            [(_, how)] if fix => Ok(*how),
            [(name, _)] => Err(CliError::Usage(format!("--{name} goes with --fix"))),
            _ => Err(CliError::Usage("use only one of --yes, --no and --auto".into())),
        }
    }
}

pub fn fsck(args: &[String], ctx: &mut Context) -> Outcome {
    let a = Args::parse(args, &TargetOptions::values(&[]))?;
    a.reject_unknown(&TargetOptions::known(&["fix", "allow-pc-disk", "yes", "no", "auto"]))?;
    let spec = a.require(0, "target")?;
    let opts = TargetOptions::from_args(&a)?;
    let (partition, _) = split_partition(a.positional.get(1..).unwrap_or_default());
    let fix = a.has("fix");
    let answers = Answers::from_args(&a, fix)?;

    let mut session = Session::open_for_fsck(spec, partition.as_deref(), fix, a.has("allow-pc-disk"), &opts)?;
    opts.announce(ctx, fix);
    say!(
        ctx,
        "checking {} ({})...",
        session.partition.name(),
        size::format(session.partition.length())
    );
    let report = session.volume.check(false, |_| {})?;
    show_issues(ctx, &report);
    show_totals(ctx, &report);

    if !fix {
        if report.errors() > 0 {
            say!(
                ctx,
                "The volume has real damage. Copy your files off before doing anything else to it."
            );
            return Ok(1);
        }
        if report.warnings() > 0 {
            say!(ctx, "No damage, but there are warnings. --fix can go through them.");
        } else {
            say!(ctx, "Clean.");
        }
        return Ok(0);
    }

    if report.is_clean() {
        say!(ctx, "Clean.");
        return Ok(0);
    }

    say!(ctx);
    say!(ctx, "repairing...");
    let mut noticed = false;
    let repairs = session
        .volume
        .repair(|proposal| answer(ctx, answers, proposal, &mut noticed), |_| {})?;
    session.volume.flush()?;
    show_repairs(ctx, &repairs);

    say!(ctx);
    say!(ctx, "checking again...");
    show_issues(ctx, &repairs.after);
    show_totals(ctx, &repairs.after);
    if repairs.after.errors() > 0 {
        say!(
            ctx,
            "The volume still has damage. Copy your files off before doing anything else to it."
        );
        return Ok(1);
    }
    if repairs.after.warnings() > 0 {
        say!(
            ctx,
            "No damage left. What is still listed isn't something this tool changes by itself."
        );
    } else {
        say!(ctx, "Clean.");
    }
    Ok(0)
}

fn show_issues(ctx: &mut Context, report: &FsckReport) {
    for issue in &report.issues {
        let severity = match issue.severity {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Error => "error",
        };
        say!(ctx, "  {severity:<7} {}", issue.message);
    }
}

fn show_totals(ctx: &mut Context, report: &FsckReport) {
    say!(
        ctx,
        "{} folders, {} files, {} of data, {} clusters in use",
        report.directories,
        report.files,
        size::format(report.file_bytes),
        report.used_clusters
    );
}

fn show_repairs(ctx: &mut Context, repairs: &Repairs) {
    let problems = |n: u64| if n == 1 { "problem" } else { "problems" };
    if repairs.fixed == 0 && repairs.declined == 0 && repairs.notes.is_empty() {
        say!(ctx, "Nothing was found that this tool can repair.");
    } else {
        say!(
            ctx,
            "put right {} {}, left {} {} as {}",
            repairs.fixed,
            problems(repairs.fixed),
            repairs.declined,
            problems(repairs.declined),
            if repairs.declined == 1 { "it was" } else { "they were" }
        );
    }
    if let Some(folder) = &repairs.moved_to
        && repairs.moved_files > 0
    {
        say!(
            ctx,
            "moved {} leaked cluster{} into {} file{} in {folder} (FILE000 and so on)",
            repairs.moved_clusters,
            if repairs.moved_clusters == 1 { "" } else { "s" },
            repairs.moved_files,
            if repairs.moved_files == 1 { "" } else { "s" }
        );
    }
    if !repairs.taken_out.is_empty() {
        say!(
            ctx,
            "took out {} folder{} that couldn't be read",
            repairs.taken_out.len(),
            if repairs.taken_out.len() == 1 { "" } else { "s" }
        );
        for taken in &repairs.taken_out {
            say!(ctx, "  {}", taken.path);
        }
        if let Some(note) = &repairs.note {
            say!(
                ctx,
                "what they held is in files next to a note that says which folder was which: {note}"
            );
        }
    }
    if repairs.freed_clusters > 0 {
        say!(ctx, "released {} clusters", repairs.freed_clusters);
    }
    for note in &repairs.notes {
        say!(ctx, "  note    {note}");
    }
}

/// Says what is wrong and what would be done, and what the answer is.
fn answer(ctx: &mut Context, how: Answers, proposal: &Proposal, noticed: &mut bool) -> bool {
    // With nobody to ask, the other ways out of a problem aren't taken
    if proposal.alternative && matches!(how, Answers::No | Answers::Auto) {
        return false;
    }
    if !*noticed {
        *noticed = true;
        say!(
            ctx,
            "Repairs change the volume. If it matters, back it up first, or try this with --diff FILE to see what it would do."
        );
    }
    if !proposal.alternative {
        say!(ctx);
        if proposal.path.is_empty() {
            say!(ctx, "  {}", proposal.problem);
        } else {
            say!(ctx, "  {}: {}", proposal.path, proposal.problem);
        }
    }

    let hint = if proposal.safe { "[Y/n]" } else { "[y/N]" };
    let decided = |ctx: &mut Context, yes: bool, why: &str| {
        say!(
            ctx,
            "  {} {hint} {}{why}",
            proposal.question,
            if yes { "y" } else { "n" }
        );
        yes
    };
    match how {
        Answers::Yes if proposal.kind == ProposalKind::FreeLeakedChains => {
            decided(ctx, false, " (--yes never releases leaked clusters)")
        }
        Answers::Yes => decided(ctx, true, " (--yes)"),
        Answers::No => decided(ctx, false, " (--no)"),
        Answers::Auto => decided(ctx, proposal.safe, " (--auto)"),
        Answers::Ask => loop {
            let _ = write!(ctx.out, "  {} {hint} ", proposal.question);
            let _ = ctx.out.flush();
            let Some(line) = read_line(ctx) else {
                say!(ctx);
                say!(ctx, "  no answer, left as it is");
                return false;
            };
            match line.trim().to_ascii_lowercase().as_str() {
                "" => return proposal.safe,
                "y" | "yes" => return true,
                "n" | "no" => return false,
                _ => say!(ctx, "  Answer y or n."),
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use fx_platform::DiskInfo;

    use super::*;

    fn disk(logical: u32, physical: u32) -> DiskInfo {
        DiskInfo {
            id: "sdb".into(),
            path: "/dev/sdb".into(),
            length: 250_059_350_016,
            sector_size: logical,
            physical_sector_size: physical,
            model: "ST9250315AS".into(),
            serial: String::new(),
            bus: "USB".into(),
            removable: true,
            has_volumes: false,
            is_system: false,
        }
    }

    fn proposal(kind: ProposalKind, safe: bool, alternative: bool) -> Proposal {
        Proposal {
            kind,
            path: String::new(),
            problem: "3 clusters belong to nothing".into(),
            question: "Do it?".into(),
            safe,
            alternative,
        }
    }

    /// What comes back from answering a question, and what was said.
    fn answered(how: Answers, input: &str, proposal: &Proposal) -> (bool, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut stdin = std::io::Cursor::new(input.as_bytes().to_vec());
        let mut ctx = Context {
            out: &mut out,
            err: &mut err,
            input: &mut stdin,
            cancel: fx_core::copy::Cancel::new(),
        };
        let yes = answer(&mut ctx, how, proposal, &mut false);
        (yes, String::from_utf8_lossy(&out).into_owned())
    }

    #[test]
    fn yes_never_releases_leaked_clusters_even_when_asked_to_say_yes_to_everything() {
        let release = proposal(ProposalKind::FreeLeakedChains, false, true);
        let (yes, said) = answered(Answers::Yes, "", &release);
        assert!(!yes);
        assert!(said.contains("--yes never releases leaked clusters"), "{said}");
        // but it does say yes to the rest, the ones that lose something included
        let trim = proposal(ProposalKind::TrimChain, false, false);
        assert!(answered(Answers::Yes, "", &trim).0);
        // and the answer given by hand is still the user's to give
        assert!(answered(Answers::Ask, "y\n", &release).0);
    }

    #[test]
    fn auto_says_yes_only_to_what_is_safe_and_never_to_another_way_out() {
        let safe = proposal(ProposalKind::CutChain, true, false);
        let loses = proposal(ProposalKind::TrimChain, false, false);
        let other = proposal(ProposalKind::RemoveEntry, true, true);
        assert!(answered(Answers::Auto, "", &safe).0);
        assert!(!answered(Answers::Auto, "", &loses).0);
        let (yes, said) = answered(Answers::Auto, "", &other);
        assert!(!yes);
        assert!(said.is_empty(), "alternatives aren't even listed: {said}");
    }

    #[test]
    fn the_default_answer_follows_whether_the_fix_is_safe() {
        let safe = proposal(ProposalKind::CutChain, true, false);
        let loses = proposal(ProposalKind::TrimChain, false, false);
        let (yes, said) = answered(Answers::Ask, "\n", &safe);
        assert!(yes);
        assert!(said.contains("[Y/n]"), "{said}");
        let (yes, said) = answered(Answers::Ask, "\n", &loses);
        assert!(!yes);
        assert!(said.contains("[y/N]"), "{said}");
        // what is typed wins over the default, in either case, and capitals don't matter
        assert!(!answered(Answers::Ask, "N\n", &safe).0);
        assert!(answered(Answers::Ask, "YES\n", &loses).0);
    }

    #[test]
    fn list_says_how_each_disk_is_addressed() {
        assert!(disk_line(&disk(512, 512), "").ends_with("512 B sectors"));
        assert!(disk_line(&disk(512, 4096), "").ends_with("512 B sectors, 4096 B physical"));
        // when the system doesn't say what is stored there is nothing to add
        assert!(disk_line(&disk(512, 0), "").ends_with("512 B sectors"));
        let line = disk_line(&disk(4096, 4096), "  [has file systems mounted]");
        assert!(line.contains("4096 B sectors  [has file systems mounted]"), "{line}");
        assert!(line.starts_with("disk:sdb"), "{line}");
    }
}
