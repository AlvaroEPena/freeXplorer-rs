//! The `freexplorer-rs` command line tool. Kept as a library with a thin main so the tests can run
//! whole commands in-process and read what they print.
#![forbid(unsafe_code)]

use std::fmt;
use std::io::{self, BufRead, Write};

use fx_core::copy::Cancel;

mod args;
mod commands;
#[cfg(test)]
mod four_k_tests;
mod sizes;
mod target;
#[cfg(test)]
mod testing;

pub use sizes::parse as parse_size;

pub struct Context<'a> {
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
    pub input: &'a mut dyn BufRead,
    pub cancel: Cancel,
}

#[derive(Debug)]
pub enum CliError {
    /// the command was used wrong, exit code 2
    Usage(String),
    /// the command was fine but couldn't be done, exit code 1
    Failed(String),
    Cancelled,
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CliError::Usage(m) | CliError::Failed(m) => f.write_str(m),
            CliError::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl From<fx_core::Error> for CliError {
    fn from(err: fx_core::Error) -> Self {
        match err {
            fx_core::Error::Cancelled => CliError::Cancelled,
            other => CliError::Failed(other.to_string()),
        }
    }
}

impl From<io::Error> for CliError {
    fn from(err: io::Error) -> Self {
        CliError::Failed(err.to_string())
    }
}

type Outcome = Result<i32, CliError>;

/// print a line, a closed pipe isn't worth failing over
macro_rules! say {
    ($ctx:expr) => {{ let _ = writeln!($ctx.out); }};
    ($ctx:expr, $($arg:tt)*) => {{ let _ = writeln!($ctx.out, $($arg)*); }};
}
macro_rules! say_err {
    ($ctx:expr, $($arg:tt)*) => {{ let _ = writeln!($ctx.err, $($arg)*); }};
}
pub(crate) use {say, say_err};

pub fn run(args: &[String], ctx: &mut Context) -> i32 {
    let Some(first) = args.first() else {
        let _ = ctx.out.write_all(HELP.as_bytes());
        return 2;
    };
    if matches!(first.as_str(), "help" | "--help" | "-h" | "/?") {
        let _ = ctx.out.write_all(HELP.as_bytes());
        return 0;
    }

    let rest = &args[1..];
    let result = match first.to_lowercase().as_str() {
        "version" | "--version" => {
            say!(ctx, "freeXplorer-rs {}", env!("CARGO_PKG_VERSION"));
            Ok(0)
        }
        "list" => commands::info::list(rest, ctx),
        "info" => commands::info::info(rest, ctx),
        "fsck" => commands::info::fsck(rest, ctx),
        "recover" => commands::recover::recover(rest, ctx),
        "label" => commands::label::label(rest, ctx),
        "ls" | "dir" => commands::files::ls(rest, ctx),
        "get" => commands::files::get(rest, ctx),
        "put" => commands::files::put(rest, ctx),
        "mkdir" => commands::files::mkdir(rest, ctx),
        "rm" => commands::files::rm(rest, ctx),
        "mv" => commands::files::mv(rest, ctx),
        "format" => commands::format::format(rest, ctx),
        "new-image" => commands::format::new_image(rest, ctx),
        "backup" => commands::backup::backup(rest, ctx),
        "diff" => commands::diff::run(rest, ctx),
        "restore" => commands::backup::restore(rest, ctx),
        "mount" => commands::mount::mount(rest, ctx),
        _ => Err(CliError::Usage(format!("unknown command \"{first}\", try: help"))),
    };

    match result {
        Ok(code) => code,
        Err(CliError::Usage(message)) => {
            say_err!(ctx, "freexplorer-rs: {message}");
            2
        }
        Err(CliError::Failed(message)) => {
            say_err!(ctx, "freexplorer-rs: {message}");
            1
        }
        Err(CliError::Cancelled) => {
            say_err!(ctx, "freexplorer-rs: cancelled");
            130
        }
    }
}

const HELP: &str = "\
freeXplorer-rs command line tool

usage: freexplorer-rs <command> [options]

Targets are a physical disk (disk:3 on Windows, disk:sdb or disk:disk2 elsewhere), a raw
image file, or the folder a USB drive that a console set up is mounted in (the one that has the
Xbox360 folder in it). Physical disks need an administrator prompt (or sudo). Partitions are content,
compat, sysext and sysext2 (x2, x1, se1 and se2 work too).

looking around
  list [--scan]                         show the disks connected to this computer
  info <target> [--usage] [--find-volumes]
                                        show the partitions on a drive or image
         --find-volumes reads all of the drive and says where every XTAF or FATX volume is,
         which is for a drive that isn't recognised, a USB drive for one
  recover <target> [partition] [--extract FOLDER] [--path TEXT] [--only-intact] [--all]
         [--no-leaked-chains]
         looks for files and folders that were deleted and says how sure it is of each. It never
         writes to the drive. What was deleted keeps its name, its size and its date, but not the list
         of clusters it was in, so that is guessed: from its first cluster on, the free ones are taken
         one after the other. intact: they were free and in one run. scattered: clusters in use had to
         be skipped, or a chain of leaked ones was taken in. contested: another deleted file's guess
         has some of the same clusters. lost: there is nothing to read. --extract FOLDER copies what
         can be read there, with the folders it was in and a recovery-report.txt, and gives a name
         that isn't taken to a file that would have the same one. --path only keeps what has TEXT in
         its path, --all lists what is lost too, --only-intact leaves out the rest, and
         --no-leaked-chains doesn't take in chains of clusters that belong to nothing.
  fsck <target> [partition] [--fix [--auto | --yes | --no]]
                                        check a partition for damage
         --fix asks about each repair before it makes it: cutting a chain that goes wrong,
         correcting a size, giving a file its own copy of clusters it shares, marking entries
         that can't be right as deleted so the folder can be read again (or, if that is turned
         down, taking the folder out, with a note in lost_found that says which one it was),
         and moving leaked clusters into a lost_found folder as files. Nothing is changed that
         isn't said yes to.
         --auto answers what is safe to answer yes to and leaves the rest alone, --yes answers
         yes to everything (it never releases leaked clusters), and --no answers no and so shows
         what would be asked.
  ls <target> [partition] [path] [-l]   list a directory
  label <target> [partition] [NAME | --clear]   show the volume label, or change it (15 characters)

moving files
  get <target> [partition] <path> <dest>        copy a file or folder to this computer
       [--force] [--quiet] [--tolerate-read-errors [--max-unreadable SIZE]]
         --tolerate-read-errors zero-fills unreadable ranges of the files and writes a
         .bad-sectors.txt report (sectors that follow each other are one range). It stops, keeping
         what it copied, when --max-unreadable in a row (64M unless given) can't be read.
         A folder whose entry leads back to one that was already copied (damage) is skipped
         and reported instead of being copied over and over.
  put <target> [partition] <source> <path>      copy a file or folder onto the drive
       [--force] [--quiet] [--verify] [--dry-run]
         --verify reads each copied file back from the drive (not from the system's memory, where
         that can be done) and compares SHA-256, then opens the volume again from scratch and
         checks its structure. --dry-run reports FATX invalid or shortened names and
         case-insensitive collisions without writing anything.
  mkdir <target> [partition] <path>
  rm <target> [partition] <path> [-r]
  mv <target> [partition] <from> <to>

formatting
  format <target> (--all | --partitions a,b | --whole) [--label NAME] [--cluster-size 16K]
         [--content-size 100G] [--dry-run] [--yes] [--confirm \"disk 3\"]
  new-image <file> --size 8G [--partition]     make an empty drive image to practice on

try-out changes files (what --diff keeps)
  diff list <target> --diff FILE [partition]   compare a try-out with the base drive
         Reads every file on both sides, which is the only way to be sure of what differs, so a
         big drive takes a while. It can be stopped, and it writes nothing.
  diff apply <target> <FILE> <backup> [--confirm \"disk 3\"] [--yes]
         Asks for confirmation, makes a verified backup of the whole drive at <backup> (keep it on
         another physical drive), writes the changes and checks the drive again. If it is
         interrupted, run it again with the same FILE: it checks every block and goes on from
         where it stopped. It can be stopped while the backup is made, not once writing starts.
  diff discard <FILE> [--yes]                  delete a try-out changes file

backups (a backup is an exact copy of the whole drive, every partition included)
  backup <target> <file> [--no-verify] [--no-sparse] [--tolerate-read-errors [--max-unreadable SIZE]]
         A .sha256 file is saved beside the backup and checked before a restore. The check after
         writing reads the file back from the disk, not from the system's memory, where that can
         be done.
         --tolerate-read-errors is for an old or failing drive. It copies everything that reads
         fine first, then goes back over the damaged parts a sector at a time, zero-fills what
         can't be read and writes a .bad-sectors.txt report. It gives up (deleting what it made)
         when --max-unreadable in a row (64M unless given) can't be read, which is nearly always a
         cable that came out. The backup is marked incomplete.
  restore <file> <target> [--keep-header] [--no-verify] [--allow-incomplete] [--confirm \"disk 3\"] [--yes]
         The target has to be at least as big as the drive the backup came from. The backup is
         checked against its .sha256 before anything is written, and the drive is read back
         afterwards (from the drive itself, where that can be done) unless --no-verify.
         An incomplete backup (one that has zeros where parts of the drive couldn't be read, with
         a .bad-sectors.txt report beside it and a marker in its .sha256) is refused unless
         --allow-incomplete is given: the drive it makes will be missing that data.
         --keep-header leaves the target's own first 512 KB, its security sector, as it
         is. Only for a drive the console sees at the same size as the original.

mounting (needs WinFsp on Windows, FUSE on Linux, macFUSE on macOS, see the readme)
  mount <target> [partition|all] [--rw] [--letter X: | --folder PATH] [--hold SECONDS]
        [--uid N] [--gid N] [--mask 022] [-o allow_other,noexec,...] [--background [--log FILE]]
        --uid, --gid and --mask (Linux and macOS) say who the files belong to and which permission
        bits nobody gets. -o takes FUSE options like mount does (ro and rw as well).
        --background mounts, then goes on in the background with no terminal until the drive is
        unmounted from outside (fusermount3 -u FOLDER). Without it, Enter or Ctrl+C unmounts, and
        so does unmounting from outside.

Options for every command that opens a drive or an image (all but format, new-image, backup and restore)
  --diff FILE            keep every change in FILE and never write to the drive itself. The drive is
                         opened read-only, so this is the safe way to try put, rm, mv, mkdir, label,
                         fsck --fix and mount --rw on a real drive. Give the same FILE to later
                         commands to see the changes. Use `diff list`, `diff apply` or `diff discard`
                         to review, apply or remove the changes. The file is tied to the drive's
                         size and contents, not to where it is plugged in or kept, so it still
                         fits after the drive changes port or the image is moved. New files use
                         FXDIFF02; older FXDIFF01 files must be recreated.
  --offset POS --size N  the FATX partition starts at byte POS (0x130EB0000, 4G) and is N long, for
                         dumps and drives that aren't laid out like a console's. The size has to be
                         exactly the partition's, it decides where the file table is.
  --cutname              shorten names longer than 42 characters instead of refusing them. The long
                         name keeps working as long as this is on, it becomes START~hash.ext.

Everything is read-only unless the command is one that changes things. Mounts are
read-only unless you pass --rw. On Windows a mount without --letter or --folder takes a
free drive letter, counting down from Z, and shows up in This PC. On Linux and macOS it
goes in a folder called freeXplorer-rs in your home folder unless you give one with --folder.

On Windows, mounting uses WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos
https://github.com/winfsp/winfsp
";
