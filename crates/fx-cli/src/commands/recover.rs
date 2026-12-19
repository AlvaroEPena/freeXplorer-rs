use std::fs::{self, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use fx_core::fatx::{Deleted, DeletedEntry, FindOptions, Recoverability};
use fx_core::size;

use crate::args::Args;
use crate::target::{Session, TargetOptions, split_partition};
use crate::{CliError, Context, Outcome, say};

/// Looks for what was deleted on a partition, and says how sure it is of each, or gets it out to a
/// folder of this computer. It never writes to the drive.
pub fn recover(args: &[String], ctx: &mut Context) -> Outcome {
    let a = Args::parse(args, &TargetOptions::values(&["extract", "path"]))?;
    a.reject_unknown(&TargetOptions::known(&[
        "extract",
        "path",
        "only-intact",
        "all",
        "no-leaked-chains",
    ]))?;
    let spec = a.require(0, "target")?;
    let opts = TargetOptions::from_args(&a)?;
    let (partition, _) = split_partition(a.positional.get(1..).unwrap_or_default());
    let extract = match a.get("extract") {
        Some(folder) => Some(PathBuf::from(folder)),
        None if a.has("extract") => return Err(CliError::Usage("--extract needs a folder".into())),
        None => None,
    };
    let only = a.get("path").map(str::to_lowercase);
    if only.is_none() && a.has("path") {
        return Err(CliError::Usage("--path needs some text to look for in the path".into()));
    }

    let mut session = Session::open_with(spec, partition.as_deref(), false, false, &opts)?;
    opts.announce(ctx, false);
    say!(
        ctx,
        "looking for deleted files in {} ({})...",
        session.partition.name(),
        size::format(session.partition.length())
    );
    let found = session.volume.find_deleted(FindOptions {
        adopt_leaked_chains: !a.has("no-leaked-chains"),
    })?;
    for note in &found.notes {
        say!(ctx, "  note    {note}");
    }

    let shown: Vec<&DeletedEntry> = found
        .entries
        .iter()
        .filter(|e| only.as_ref().is_none_or(|text| e.path.to_lowercase().contains(text)))
        .filter(|e| a.has("all") || e.chances.can_be_read())
        .filter(|e| !a.has("only-intact") || e.chances == Recoverability::Intact)
        .collect();

    let totals = |which: Recoverability| found.entries.iter().filter(|e| e.chances == which).count();
    if found.entries.is_empty() {
        say!(ctx, "No deleted files were found.");
        return Ok(0);
    }
    say!(
        ctx,
        "{} deleted: {} intact, {} scattered, {} contested, {} lost",
        found.entries.len(),
        totals(Recoverability::Intact),
        totals(Recoverability::Scattered),
        totals(Recoverability::Contested),
        totals(Recoverability::Lost)
    );

    if let Some(folder) = extract {
        return extract_to(ctx, &session, &found, &shown, &folder);
    }

    for entry in &shown {
        list_entry(ctx, entry);
    }
    let hidden = found.entries.len() - found.entries.iter().filter(|e| e.chances.can_be_read()).count();
    if hidden > 0 && !a.has("all") {
        say!(ctx, "({hidden} more can't be recovered, --all lists them)");
    }
    if shown
        .iter()
        .any(|e| e.chances != Recoverability::Intact && e.chances.can_be_read())
    {
        say!(
            ctx,
            "What is scattered or contested may be partly wrong. --extract FOLDER gets them out to look at."
        );
    }
    Ok(0)
}

fn when(entry: &DeletedEntry) -> String {
    entry.modified.to_string().chars().take(16).collect()
}

fn list_entry(ctx: &mut Context, entry: &DeletedEntry) {
    let size = if entry.is_folder {
        "<folder>".to_string()
    } else {
        size::format(entry.size)
    };
    say!(
        ctx,
        "  {:<9} {:>9}  {}  {}{}",
        entry.chances.name(),
        size,
        when(entry),
        entry.path,
        if entry.is_folder { "\\" } else { "" }
    );
    if !entry.why.is_empty() {
        say!(ctx, "              {}", entry.why);
    }
}

/// A piece of a path as a name on this computer. A FATX name can't have a slash, but it can be
/// made of dots, which would climb out of the folder, and Windows doesn't take names that end in
/// a dot or a space, or ones that are devices.
fn host_component(name: &str) -> String {
    let trimmed = name.trim_end_matches(['.', ' ']);
    if trimmed.is_empty() {
        return format!("_{}_", name.replace(' ', "_"));
    }
    let stem = trimmed.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.ends_with(|c: char| c.is_ascii_digit() && c != '0'));
    let mut safe = if reserved {
        format!("_{trimmed}")
    } else {
        trimmed.to_string()
    };
    if trimmed.len() != name.len() {
        safe.push('_');
    }
    safe
}

/// Where in `root` a path on the drive goes, and a name that isn't taken if the one it has is.
fn host_path(root: &Path, drive_path: &str, is_folder: bool) -> PathBuf {
    let mut path = root.to_path_buf();
    for part in drive_path.split('\\').filter(|p| !p.is_empty()) {
        path.push(host_component(part));
    }
    if is_folder {
        return path;
    }
    let mut candidate = path.clone();
    let mut n = 2;
    while candidate.exists() {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (stem, ext) = match name.rfind('.') {
            Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
            _ => (name.as_str(), ""),
        };
        candidate = path.with_file_name(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    candidate
}

fn extract_to(
    ctx: &mut Context,
    session: &Session,
    found: &Deleted,
    shown: &[&DeletedEntry],
    folder: &Path,
) -> Outcome {
    fs::create_dir_all(folder)?;
    let mut report = String::new();
    report.push_str("What was found as deleted, and how sure the guess for each is.\n");
    report.push_str("intact: its clusters are free and in one run. scattered and contested may be partly wrong.\n\n");
    for note in &found.notes {
        report.push_str(&format!("note: {note}\n"));
    }

    let (mut done, mut failed, mut bytes) = (0u64, 0u64, 0u64);
    for entry in shown.iter().filter(|e| e.chances.can_be_read()) {
        let line_start = format!(
            "{:<9} {:>10} {}  {}",
            entry.chances.name(),
            if entry.is_folder {
                "<folder>".into()
            } else {
                entry.size.to_string()
            },
            when(entry),
            entry.path
        );
        if entry.is_folder {
            let made = fs::create_dir_all(host_path(folder, &entry.path, true));
            report.push_str(&format!("{line_start}\\\n"));
            if let Err(err) = made {
                failed += 1;
                say!(ctx, "  failed  {}: {err}", entry.path);
            }
            continue;
        }

        let target = host_path(folder, &entry.path, false);
        let result = (|| -> Result<u64, CliError> {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            let file = OpenOptions::new().write(true).create_new(true).open(&target)?;
            let mut out = BufWriter::new(file);
            let written = session.volume.read_deleted(entry, &mut out);
            let finished = written.and_then(|n| out.flush().map(|()| n).map_err(Into::into));
            match finished {
                Ok(n) => Ok(n),
                Err(err) => {
                    drop(out);
                    let _ = fs::remove_file(&target);
                    Err(err.into())
                }
            }
        })();
        match result {
            Ok(n) => {
                done += 1;
                bytes += n;
                say!(
                    ctx,
                    "  {:<9} {}  ({})",
                    entry.chances.name(),
                    target.display(),
                    size::format(n)
                );
                report.push_str(&format!("{line_start}\n"));
                if !entry.why.is_empty() {
                    report.push_str(&format!("            {}\n", entry.why));
                }
                if let (Some(first), Some(last)) = (entry.clusters.first(), entry.clusters.last()) {
                    report.push_str(&format!(
                        "            {} clusters, from {first} to {last}\n",
                        entry.clusters.len()
                    ));
                }
            }
            Err(err) => {
                failed += 1;
                say!(ctx, "  failed  {}: {err}", entry.path);
                report.push_str(&format!("{line_start}\n            not written: {err}\n"));
            }
        }
    }

    let report_path = unique_report(folder);
    fs::write(&report_path, report)?;
    say!(
        ctx,
        "{done} file{} recovered ({}), {failed} failed. The list of what each one is worth is in {}",
        if done == 1 { "" } else { "s" },
        size::format(bytes),
        report_path.display()
    );
    if shown
        .iter()
        .any(|e| e.chances.can_be_read() && e.chances != Recoverability::Intact)
    {
        say!(
            ctx,
            "Check the ones that aren't intact before relying on them: they may be partly somebody else's data."
        );
    }
    Ok(if failed > 0 { 1 } else { 0 })
}

fn unique_report(folder: &Path) -> PathBuf {
    let mut path = folder.join("recovery-report.txt");
    let mut n = 2;
    while path.exists() {
        path = folder.join(format!("recovery-report ({n}).txt"));
        n += 1;
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_would_climb_out_of_the_folder_or_that_windows_refuses_are_made_safe() {
        assert_eq!(host_component("save.dat"), "save.dat");
        assert_eq!(host_component("My Game"), "My Game");
        assert_eq!(host_component(".."), "_.._");
        assert_eq!(host_component("."), "_._");
        assert_eq!(host_component("trailing. "), "trailing_");
        assert_eq!(host_component("CON"), "_CON");
        assert_eq!(host_component("nul.txt"), "_nul.txt");
        assert_eq!(host_component("COM1"), "_COM1");
        // what only looks like a device is left as it is
        assert_eq!(host_component("COM0"), "COM0");
        assert_eq!(host_component("CONSOLE"), "CONSOLE");
        assert_eq!(host_component("COM10"), "COM10");
    }

    #[test]
    fn a_path_on_the_drive_goes_under_the_folder_and_never_over_a_file_that_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let first = host_path(dir.path(), "\\Games\\save.dat", false);
        assert_eq!(first, dir.path().join("Games").join("save.dat"));
        fs::create_dir_all(first.parent().unwrap()).unwrap();
        fs::write(&first, b"x").unwrap();
        let second = host_path(dir.path(), "\\Games\\save.dat", false);
        assert_eq!(second, dir.path().join("Games").join("save (2).dat"));
        fs::write(&second, b"x").unwrap();
        assert_eq!(
            host_path(dir.path(), "\\Games\\save.dat", false),
            dir.path().join("Games").join("save (3).dat")
        );
        // a folder that is there is just used, and a name with no dot gets its number at the end
        assert_eq!(host_path(dir.path(), "\\Games", true), dir.path().join("Games"));
        fs::write(dir.path().join("README"), b"x").unwrap();
        assert_eq!(host_path(dir.path(), "\\README", false), dir.path().join("README (2)"));
        // and nothing can climb out
        assert_eq!(
            host_path(dir.path(), "\\..\\x", false),
            dir.path().join("_.._").join("x")
        );
    }
}
