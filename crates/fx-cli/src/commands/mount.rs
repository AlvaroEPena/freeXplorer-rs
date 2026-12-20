use std::fs::{self, File};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use fx_core::xbox360::scanner::{self, DetectedPartition};
use fx_mount::{MountOptions, Mounted};

use crate::args::Args;
use crate::target::{Target, TargetOptions, pick};
use crate::{CliError, Context, Outcome, say, say_err};

/// The copy of the program that keeps a --background mount going prints this when it's mounted,
/// which is how the copy the user started knows it can stop waiting.
const READY: &str = "@@mounted@@";

// mount <target> [partition|all] [--rw] [--letter X: | --folder PATH] [--hold SECONDS]
//     [--uid N] [--gid N] [--mask 022] [-o options] [--background [--log FILE]]
pub fn mount(args: &[String], ctx: &mut Context) -> Outcome {
    let a = Args::parse(
        args,
        &TargetOptions::values(&["letter", "folder", "hold", "uid", "gid", "mask", "o", "log"]),
    )?;
    a.reject_unknown(&TargetOptions::known(&[
        "rw",
        "letter",
        "folder",
        "hold",
        "allow-pc-disk",
        "uid",
        "gid",
        "mask",
        "o",
        "log",
        "background",
        "daemon",
        // only ever given by the program to itself, see spawn_background
        "background-child",
    ]))?;
    let spec = a.require(0, "target")?;
    let opts = TargetOptions::from_args(&a)?;
    if a.has("letter") && !cfg!(windows) {
        return Err(CliError::Usage(
            "--letter is for Windows, give a folder with --folder PATH instead".into(),
        ));
    }
    for only_here in ["uid", "gid", "mask", "o", "background", "daemon", "log"] {
        if cfg!(windows) && a.has(only_here) {
            return Err(CliError::Usage(format!(
                "--{only_here} is for Linux and macOS, Windows has no use for it"
            )));
        }
    }
    let which = a.positional.get(1).map(String::as_str);

    // -o is a list in the way mount takes it, ro and rw in it mean the same as leaving --rw out or in
    let listed: Vec<&str> = a
        .get("o")
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|o| !o.is_empty())
        .collect();
    let (asks_ro, asks_rw) = (listed.contains(&"ro"), listed.contains(&"rw"));
    if asks_ro && (a.has("rw") || asks_rw) {
        return Err(CliError::Usage(
            "-o ro and read/write (--rw, -o rw) can't both be asked for".into(),
        ));
    }
    let write = a.has("rw") || asks_rw;

    let child = a.has("background-child");
    // The copy that carries on in the background leaves the terminal's session, so that closing the
    // terminal doesn't end it. It does this itself, the moment it starts: it was spawned just now,
    // so it isn't the leader of a process group and can do it, and nothing is needed between
    // spawning it and running it.
    #[cfg(unix)]
    if child {
        let _ = rustix::process::setsid();
    }
    let background = a.has("background") || a.has("daemon");
    if background && a.has("hold") {
        return Err(CliError::Usage(
            "--background keeps the drive mounted until it's unmounted, it can't be used with --hold".into(),
        ));
    }
    if a.has("log") && !(background || child) {
        return Err(CliError::Usage("--log goes with --background".into()));
    }
    let mount_options = MountOptions {
        uid: a.get("uid").map(|t| parse_id(t, "uid")).transpose()?,
        gid: a.get("gid").map(|t| parse_id(t, "gid")).transpose()?,
        mask: a.get("mask").map(parse_mask).transpose()?,
        fuse_options: listed.iter().map(|o| o.to_string()).collect(),
    };

    if !fx_mount::driver_installed() {
        say_err!(
            ctx,
            "freexplorer-rs: {} isn't installed. It's the free driver that lets this computer show a FATX partition as a drive.",
            fx_mount::DRIVER_NAME
        );
        say_err!(
            ctx,
            "Install it from {} (or: winget install WinFsp.WinFsp on Windows) and run this again.",
            fx_mount::DRIVER_PAGE
        );
        return Ok(1);
    }

    if background && !child {
        return spawn_background(args, ctx, a.get("log"));
    }

    let target = Target::open_with(spec, write, a.has("allow-pc-disk"), &opts)?;
    let scan = scanner::scan(target.device.as_ref())?;

    let chosen: Vec<DetectedPartition> = match which {
        None => all_mountable(&scan)?,
        Some(w) if w.eq_ignore_ascii_case("all") => all_mountable(&scan)?,
        Some(w) => vec![pick(&scan, Some(w))?],
    };
    if (a.has("letter") || a.has("folder")) && chosen.len() > 1 {
        return Err(CliError::Usage(
            "--letter and --folder only make sense for one partition, name it instead of using \"all\"".into(),
        ));
    }
    if a.has("letter") && a.has("folder") {
        return Err(CliError::Usage("pick either --letter or --folder".into()));
    }
    let hold = a.get("hold").map(parse_hold).transpose()?;
    let point = a
        .get("folder")
        .map(str::to_string)
        .or(a.get("letter").map(normalize_letter).transpose()?);
    opts.announce(ctx, write);

    let mut mounted: Vec<Mounted> = Vec::new();
    let result = (|| -> Result<(), CliError> {
        for p in &chosen {
            let mut volume = scanner::open_partition(&target.device, p, write)?;
            volume.set_shorten_names(opts.cutname);
            say!(ctx, "reading {}...", p.name());
            if write {
                let report = volume.check(false, |_| {})?;
                if report.errors() > 0 {
                    return Err(CliError::Failed(format!(
                        "refusing to mount {} read/write: fsck found {} structural error(s); mount read-only and copy your data off first",
                        p.name(),
                        report.errors()
                    )));
                }
            }
            volume.scan_free_space(|_| {})?;
            let label = volume
                .label()?
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| p.name().to_string());
            let m = fx_mount::mount_with(volume, &label, point.as_deref(), &mount_options)
                .map_err(|e| CliError::Failed(e.to_string()))?;
            say!(
                ctx,
                "{} is now {} ({})",
                p.name(),
                m.mount_point(),
                if m.read_only() { "read-only" } else { "read/write" }
            );
            mounted.push(m);
        }

        if child {
            say!(ctx, "{READY}");
            wait(ctx, &mounted, Wait::Forever);
        } else if let Some(seconds) = hold {
            say!(ctx, "Mounted for {seconds} seconds (Ctrl+C to stop sooner).");
            wait(ctx, &mounted, Wait::Seconds(seconds));
        } else {
            say!(ctx, "Press Enter (or Ctrl+C) to unmount, or unmount it from outside.");
            wait(ctx, &mounted, Wait::Enter);
        }
        Ok(())
    })();

    let mut failed = false;
    for m in mounted {
        say!(ctx, "unmounting {}", m.mount_point());
        if let Err(err) = m.unmount() {
            say_err!(ctx, "freexplorer-rs: {err}");
            failed = true;
        }
    }
    result?;
    Ok(i32::from(failed))
}

/// Starts the program again as a copy that has no terminal, mounts there and keeps the drive
/// mounted until it's unmounted from outside (fusermount3 -u, umount) or the copy is told to
/// stop. This copy waits until the mount is up, or has failed, says what happened and ends.
fn spawn_background(args: &[String], ctx: &mut Context, log: Option<&str>) -> Outcome {
    let exe = std::env::current_exe()
        .map_err(|e| CliError::Failed(format!("can't find this program to start it again: {e}")))?;
    let keep = log.is_some();
    let log_path = log
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join(format!("freexplorer-rs-{}.log", std::process::id())));
    let file = File::create(&log_path)
        .map_err(|e| CliError::Failed(format!("can't write the log {}: {e}", log_path.display())))?;

    let mut child_args = vec!["mount".to_string()];
    child_args.extend(
        args.iter()
            .filter(|a| !matches!(a.as_str(), "--background" | "--daemon"))
            .cloned(),
    );
    child_args.push("--background-child".into());

    let mut command = Command::new(exe);
    command
        .args(&child_args)
        .stdin(Stdio::null())
        .stdout(Stdio::from(file.try_clone()?))
        .stderr(Stdio::from(file));
    let mut child = command
        .spawn()
        .map_err(|e| CliError::Failed(format!("couldn't start the background copy: {e}")))?;

    let started = Instant::now();
    let mut shown = 0;
    let forget_log = || {
        if !keep {
            let _ = fs::remove_file(&log_path);
        }
    };
    loop {
        let text = fs::read_to_string(&log_path).unwrap_or_default();
        let ready = text.find(READY);
        let upto = ready.unwrap_or_else(|| text.rfind('\n').map_or(0, |i| i + 1));
        if upto > shown {
            let _ = ctx.out.write_all(&text.as_bytes()[shown..upto]);
            shown = upto;
        }
        if ready.is_some() {
            forget_log();
            say!(
                ctx,
                "Running in the background (process {}). Unmount it with fusermount3 -u <folder> (umount on macOS), that saves what's left and ends it.",
                child.id()
            );
            return Ok(0);
        }
        if let Some(status) = child.try_wait()? {
            let rest = text.get(shown..).unwrap_or_default();
            if !rest.is_empty() {
                let _ = ctx.err.write_all(rest.as_bytes());
            }
            forget_log();
            return Ok(status.code().filter(|&c| c != 0).unwrap_or(1));
        }
        if started.elapsed() > Duration::from_secs(600) {
            say_err!(
                ctx,
                "freexplorer-rs: the background copy (process {}) is still starting after 10 minutes, see {}",
                child.id(),
                log_path.display()
            );
            return Ok(1);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

enum Wait {
    Seconds(u64),
    Enter,
    Forever,
}

/// Until it's time to let go: Ctrl+C or a stop signal, the time being up, Enter, or every mount
/// having been unmounted from outside.
fn wait(ctx: &Context, mounted: &[Mounted], how: Wait) {
    let until = match how {
        Wait::Seconds(seconds) => Some(Instant::now() + Duration::from_secs(seconds)),
        _ => None,
    };
    // Reading a line can't be interrupted, so the thread is left behind if something else wins,
    // and the process ends right after.
    let pressed = Arc::new(AtomicBool::new(false));
    if matches!(how, Wait::Enter) {
        let flag = Arc::clone(&pressed);
        std::thread::spawn(move || {
            let mut line = String::new();
            let _ = std::io::stdin().read_line(&mut line);
            flag.store(true, Ordering::Relaxed);
        });
    }
    loop {
        if ctx.cancel.is_cancelled() || pressed.load(Ordering::Relaxed) {
            return;
        }
        if until.is_some_and(|t| Instant::now() >= t) {
            return;
        }
        if !mounted.is_empty() && mounted.iter().all(Mounted::finished) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn all_mountable(scan: &scanner::DriveScan) -> Result<Vec<DetectedPartition>, CliError> {
    let found: Vec<DetectedPartition> = scan.partitions.iter().filter(|p| p.can_mount()).cloned().collect();
    if found.is_empty() {
        return Err(CliError::Usage("there are no FATX partitions here to mount".into()));
    }
    Ok(found)
}

fn parse_hold(text: &str) -> Result<u64, CliError> {
    text.parse::<u64>()
        .ok()
        .filter(|&s| s >= 1)
        .ok_or_else(|| CliError::Usage("--hold takes a number of seconds".into()))
}

fn normalize_letter(text: &str) -> Result<String, CliError> {
    let t = text.trim();
    let mut chars = t.chars();
    match (chars.next(), chars.next(), chars.next()) {
        (Some(c), None, _) | (Some(c), Some(':'), None) if c.is_ascii_alphabetic() => {
            Ok(format!("{}:", c.to_ascii_uppercase()))
        }
        _ => Err(CliError::Usage("--letter should look like X:".into())),
    }
}

fn parse_id(text: &str, what: &str) -> Result<u32, CliError> {
    text.trim().parse::<u32>().map_err(|_| {
        CliError::Usage(format!(
            "--{what} takes a number, like the one `id -{}` prints",
            &what[..1]
        ))
    })
}

/// Octal like a umask: 022, 0077, 0o27. Bits that are set are taken away.
fn parse_mask(text: &str) -> Result<u32, CliError> {
    let bad = || CliError::Usage("--mask takes an octal number like 022 or 077".into());
    let digits = text.trim().trim_start_matches("0o");
    let value = u32::from_str_radix(digits, 8).map_err(|_| bad())?;
    if value > 0o777 {
        return Err(bad());
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_tidied() {
        assert_eq!(normalize_letter("x").unwrap(), "X:");
        assert_eq!(normalize_letter(" q: ").unwrap(), "Q:");
        assert!(normalize_letter("xy").is_err());
        assert!(normalize_letter("1:").is_err());
        assert!(normalize_letter("").is_err());
    }

    #[test]
    fn masks_are_octal_and_at_most_777() {
        assert_eq!(parse_mask("022").unwrap(), 0o022);
        assert_eq!(parse_mask("0077").unwrap(), 0o077);
        assert_eq!(parse_mask("0o27").unwrap(), 0o027);
        assert_eq!(parse_mask("0").unwrap(), 0);
        for bad in ["", "8", "1000", "-1", "rwx"] {
            assert!(parse_mask(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn ids_are_plain_numbers() {
        assert_eq!(parse_id("1000", "uid").unwrap(), 1000);
        assert!(parse_id("root", "uid").is_err());
        assert!(parse_id("-1", "gid").is_err());
    }

    #[test]
    fn hold_needs_a_positive_number() {
        assert_eq!(parse_hold("30").unwrap(), 30);
        assert!(parse_hold("0").is_err());
        assert!(parse_hold("soon").is_err());
    }
}
