use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use freexplorer_rs::{Context, run};
use fx_core::copy::Cancel;
use sha2::Digest;
use tempfile::TempDir;

struct Run {
    code: i32,
    out: String,
    err: String,
}

fn exec(args: &[&str]) -> Run {
    exec_with_input(args, "")
}

fn exec_with_input(args: &[&str], input: &str) -> Run {
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut stdin = Cursor::new(input.as_bytes().to_vec());
    let code = {
        let mut ctx = Context {
            out: &mut out,
            err: &mut err,
            input: &mut stdin,
            cancel: Cancel::new(),
        };
        run(&args, &mut ctx)
    };
    Run {
        code,
        out: String::from_utf8_lossy(&out).into_owned(),
        err: String::from_utf8_lossy(&err).into_owned(),
    }
}

fn s(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// a single FATX volume image, small and quick
fn volume_image(dir: &TempDir, name: &str) -> PathBuf {
    let path = dir.path().join(name);
    let r = exec(&["new-image", s(&path), "--size", "64M", "--partition", "--label", "Test"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    path
}

fn local_tree(dir: &TempDir) -> PathBuf {
    let root = dir.path().join("Game");
    fs::create_dir_all(root.join("sub")).unwrap();
    let big: Vec<u8> = (0..300_000u32).map(|i| (i * 7 + i / 251) as u8).collect();
    fs::write(root.join("big.bin"), &big).unwrap();
    fs::write(root.join("sub").join("small.txt"), b"hello xbox").unwrap();
    fs::write(root.join("empty.dat"), b"").unwrap();
    root
}

#[test]
fn no_arguments_prints_help_and_asks_for_a_command() {
    let r = exec(&[]);
    assert_eq!(r.code, 2);
    assert!(r.out.contains("usage: freexplorer-rs"));
    assert_eq!(exec(&["help"]).code, 0);
}

#[test]
fn unknown_commands_and_options_are_usage_errors() {
    let r = exec(&["frobnicate"]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("unknown command"));

    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    let r = exec(&["ls", s(&image), "--bogus"]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("--bogus"));
}

#[test]
fn a_new_full_layout_image_is_listed_by_info() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("hdd.img");
    let r = exec(&["new-image", s(&path), "--size", "6G"]);
    assert_eq!(r.code, 0, "{}", r.err);

    let r = exec(&["info", s(&path)]);
    assert_eq!(r.code, 0);
    assert!(r.out.contains("Xbox 360 drive"));
    assert!(r.out.contains("sysext2"));
    assert!(r.out.contains("XTAF, 16 KB clusters, FAT32"));
    assert!(r.out.contains("console cache, not FATX"));
}

#[test]
fn new_image_will_not_overwrite_and_checks_the_size() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("x.img");
    fs::write(&path, b"keep me").unwrap();
    assert_eq!(exec(&["new-image", s(&path), "--size", "6G"]).code, 2);
    assert_eq!(fs::read(&path).unwrap(), b"keep me");

    let small = dir.path().join("small.img");
    let r = exec(&["new-image", s(&small), "--size", "1G"]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("needs at least"));
    assert!(!small.exists());
}

#[test]
fn files_go_in_and_come_out_the_same() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    let tree = local_tree(&dir);

    let r = exec(&["put", s(&image), s(&tree), "\\Games\\Mine"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("3 files"));

    let r = exec(&["ls", s(&image), "\\Games\\Mine", "-l"]);
    assert_eq!(r.code, 0);
    let lines: Vec<&str> = r.out.lines().collect();
    assert!(lines[0].ends_with("sub\\"), "folders first: {lines:?}");
    assert!(lines.iter().any(|l| l.contains("300000") && l.ends_with("big.bin")));
    assert!(lines.iter().any(|l| l.ends_with("empty.dat")));

    let out = dir.path().join("out");
    let r = exec(&["get", s(&image), "\\Games\\Mine", s(&out), "--quiet"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert_eq!(
        fs::read(out.join("big.bin")).unwrap(),
        fs::read(tree.join("big.bin")).unwrap()
    );
    assert_eq!(fs::read(out.join("sub").join("small.txt")).unwrap(), b"hello xbox");

    let r = exec(&["fsck", s(&image)]);
    assert_eq!(r.code, 0, "{}", r.out);
    assert!(r.out.contains("Clean."));
}

#[test]
fn put_verify_reads_each_file_back_and_compares_it() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "verified.img");
    let tree = local_tree(&dir);
    let r = exec(&["put", s(&image), s(&tree), "\\Verified", "--verify"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("read back"), "{}", r.out);
    assert!(r.out.contains("checked with SHA-256"), "{}", r.out);
    // on Linux the system is asked to forget what it remembers before reading back
    assert_eq!(
        r.out.contains("from the drive and checked"),
        cfg!(target_os = "linux"),
        "{}",
        r.out
    );
    assert!(r.out.contains("structure again after copying: 0 error(s)"), "{}", r.out);
    let destination = dir.path().join("verified-copy");
    let r = exec(&["get", s(&image), "\\Verified", s(&destination)]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert_eq!(
        fs::read(destination.join("big.bin")).unwrap(),
        fs::read(tree.join("big.bin")).unwrap()
    );
    assert_eq!(
        fs::read(destination.join("sub").join("small.txt")).unwrap(),
        b"hello xbox"
    );
}

#[test]
fn put_dry_run_reports_shortened_names_without_writing() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "dry-run.img");
    let source = dir.path().join("preview");
    fs::create_dir_all(&source).unwrap();
    fs::write(
        source.join("this_is_a_filename_longer_than_forty_two_characters.txt"),
        b"long",
    )
    .unwrap();
    fs::write(source.join("alpha.txt"), b"one").unwrap();
    let before = fs::read(&image).unwrap();
    let r = exec(&["put", s(&image), s(&source), "\\Preview", "--dry-run", "--cutname"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("SHORTEN"), "{}", r.out);
    assert!(r.out.contains("Dry run only"), "{}", r.out);
    assert_eq!(fs::read(&image).unwrap(), before, "dry-run modified the image");
    assert!(!exec(&["ls", s(&image), "\\Preview"]).out.contains("Preview"));
}

// Source-name collisions can only be created as separate host files on a case-sensitive
// filesystem. Windows and the default macOS filesystem are usually case-insensitive.
#[test]
fn put_dry_run_reports_case_collisions_without_writing() {
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("case-probe");
    fs::create_dir_all(&source).unwrap();
    let lower = source.join("case-probe");
    let upper = source.join("CASE-PROBE");
    fs::write(&lower, b"probe").unwrap();
    let case_sensitive = !upper.exists();
    fs::remove_file(&lower).unwrap();
    if !case_sensitive {
        // The host filesystem aliases names that differ only by ASCII case, so this test cannot
        // create two separate source entries here. FATX collision handling is still tested on
        // case-sensitive hosts.
        eprintln!("skipping source-name collision check: temporary filesystem is case-insensitive");
        return;
    }

    let image = volume_image(&dir, "dry-run-collision.img");
    let source = dir.path().join("preview");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("alpha.txt"), b"one").unwrap();
    fs::write(source.join("ALPHA.txt"), b"two").unwrap();
    let before = fs::read(&image).unwrap();
    let r = exec(&["put", s(&image), s(&source), "\\Preview", "--dry-run"]);
    assert_eq!(r.code, 1, "{}{}", r.out, r.err);
    assert!(r.out.contains("case-insensitive collision"), "{}", r.out);
    assert!(r.out.contains("Dry run only"), "{}", r.out);
    assert_eq!(fs::read(&image).unwrap(), before, "dry-run modified the image");
    assert!(!exec(&["ls", s(&image), "\\Preview"]).out.contains("Preview"));
}

#[test]
fn existing_files_are_skipped_unless_forced() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    let file = dir.path().join("save.bin");
    fs::write(&file, b"first").unwrap();
    // a destination that doesn't exist yet is the new name, folders on the way are made
    assert_eq!(exec(&["put", s(&image), s(&file), "\\Saves\\save.bin"]).code, 0);

    fs::write(&file, b"second version").unwrap();
    let r = exec(&["put", s(&image), s(&file), "\\Saves"]);
    assert_eq!(r.code, 1);
    assert!(r.err.contains("already exists"));

    assert_eq!(exec(&["put", s(&image), s(&file), "\\Saves", "--force"]).code, 0);
    let out = dir.path().join("back.bin");
    assert_eq!(exec(&["get", s(&image), "\\Saves\\save.bin", s(&out)]).code, 0);
    assert_eq!(fs::read(&out).unwrap(), b"second version");

    // and the same on the way out
    let r = exec(&["get", s(&image), "\\Saves\\save.bin", s(&out)]);
    assert_eq!(r.code, 1);
    assert!(r.err.contains("--force"));
}

#[test]
fn mkdir_mv_and_rm() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    let file = dir.path().join("a.txt");
    fs::write(&file, b"data").unwrap();

    assert_eq!(exec(&["mkdir", s(&image), "\\One\\Two\\Three"]).code, 0);
    assert_eq!(exec(&["put", s(&image), s(&file), "\\One\\Two\\Three"]).code, 0);
    assert_eq!(
        exec(&["mv", s(&image), "\\One\\Two\\Three\\a.txt", "\\One\\b.txt"]).code,
        0
    );
    assert_eq!(exec(&["mv", s(&image), "\\One\\b.txt", "\\One\\Two"]).code, 0);

    let r = exec(&["ls", s(&image), "\\One\\Two"]);
    assert_eq!(r.out.lines().collect::<Vec<_>>(), ["Three\\", "b.txt"]);

    let r = exec(&["rm", s(&image), "\\One"]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("isn't empty"));

    let r = exec(&["rm", s(&image), "\\One", "-r"]);
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(r.out.contains("removed 4 items"));
    assert_eq!(exec(&["ls", s(&image)]).out, "name.txt\n");

    let r = exec(&["rm", s(&image), "\\"]);
    assert_eq!(r.code, 2);
    assert_eq!(exec(&["fsck", s(&image)]).code, 0);
}

#[test]
fn names_fatx_cant_store_are_reported_not_fatal() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    let tree = dir.path().join("mixed");
    fs::create_dir_all(&tree).unwrap();
    fs::write(tree.join("good.txt"), b"ok").unwrap();
    fs::write(tree.join("caf\u{e9}.txt"), b"nope").unwrap();

    let r = exec(&["put", s(&image), s(&tree), "\\Mixed"]);
    assert_eq!(r.code, 1);
    assert!(r.out.contains("1 file"));
    assert!(r.err.contains("isn't a name FATX can store"));
    assert!(r.out.contains("1 failed"));
}

#[test]
fn format_asks_first_and_dry_run_writes_nothing() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    let file = dir.path().join("a.txt");
    fs::write(&file, b"data").unwrap();
    assert_eq!(exec(&["put", s(&image), s(&file), "\\"]).code, 0);

    let r = exec(&["format", s(&image), "--whole", "--dry-run"]);
    assert_eq!(r.code, 0);
    assert!(r.out.contains("Dry run, nothing was written."));
    assert!(exec(&["ls", s(&image)]).out.contains("a.txt"));

    let r = exec_with_input(&["format", s(&image), "--whole"], "no\n");
    assert_eq!(r.code, 1);
    assert!(r.out.contains("Not confirmed"));
    assert!(exec(&["ls", s(&image)]).out.contains("a.txt"));

    let r = exec(&["format", s(&image), "--whole", "--yes", "--label", "Fresh"]);
    assert_eq!(r.code, 0, "{}", r.err);
    assert_eq!(exec(&["ls", s(&image)]).out, "name.txt\n");
    assert!(exec(&["info", s(&image)]).out.contains("\"Fresh\""));
}

#[test]
fn format_wants_to_know_what_to_format() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    assert_eq!(exec(&["format", s(&image)]).code, 2);
    assert_eq!(exec(&["format", s(&image), "--all", "--whole"]).code, 2);
    // a single volume image has no console layout to format
    let r = exec(&["format", s(&image), "--all", "--dry-run"]);
    assert_ne!(r.code, 0);
}

#[test]
fn how_much_unreadable_is_too_much_is_set_with_a_size_and_only_for_tolerant_copies() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    let backup = dir.path().join("a.bak");

    // it means nothing on its own, and a size that small can't be right
    let r = exec(&["backup", s(&image), s(&backup), "--max-unreadable", "1M"]);
    assert_eq!(r.code, 2, "{}{}", r.out, r.err);
    assert!(
        r.err.contains("only means something with --tolerate-read-errors"),
        "{}",
        r.err
    );
    let r = exec(&[
        "backup",
        s(&image),
        s(&backup),
        "--tolerate-read-errors",
        "--max-unreadable",
        "100",
    ]);
    assert_eq!(r.code, 2, "{}{}", r.out, r.err);
    assert!(r.err.contains("at least 512"), "{}", r.err);
    let r = exec(&[
        "get",
        s(&image),
        "\\",
        s(&dir.path().join("out")),
        "--max-unreadable",
        "1M",
    ]);
    assert_eq!(r.code, 2, "{}{}", r.out, r.err);
    assert!(!backup.exists());

    // together they work, and a drive with nothing wrong with it isn't marked incomplete
    let r = exec(&[
        "backup",
        s(&image),
        s(&backup),
        "--tolerate-read-errors",
        "--max-unreadable",
        "1M",
    ]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(!r.out.contains("incomplete"), "{}", r.out);
    assert!(!Path::new(&format!("{}.bad-sectors.txt", s(&backup))).exists());
    let restored = dir.path().join("b.img");
    assert_eq!(exec(&["restore", s(&backup), s(&restored)]).code, 0);
    assert_eq!(fs::read(&restored).unwrap(), fs::read(&image).unwrap());

    let out = dir.path().join("out");
    let r = exec(&[
        "get",
        s(&image),
        "\\",
        s(&out),
        "--tolerate-read-errors",
        "--max-unreadable",
        "1M",
    ]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
}

#[test]
fn backup_and_restore_round_trip() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    let file = dir.path().join("a.txt");
    fs::write(&file, b"precious").unwrap();
    assert_eq!(exec(&["put", s(&image), s(&file), "\\"]).code, 0);

    let backup = dir.path().join("a.bak");
    let r = exec(&["backup", s(&image), s(&backup)]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("SHA-256"));
    assert!(Path::new(&format!("{}.sha256", s(&backup))).exists());

    // won't overwrite a backup
    assert_eq!(exec(&["backup", s(&image), s(&backup)]).code, 2);

    // a fresh file needs no confirmation
    let restored = dir.path().join("b.img");
    let r = exec(&["restore", s(&backup), s(&restored)]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert_eq!(fs::read(&restored).unwrap(), fs::read(&image).unwrap());

    // an existing one does
    let r = exec_with_input(&["restore", s(&backup), s(&image)], "n\n");
    assert_eq!(r.code, 1);
    assert!(r.out.contains("Not confirmed"));
    let r = exec(&["restore", s(&backup), s(&image), "--yes"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
}

#[test]
fn a_damaged_backup_is_caught_before_anything_is_written() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    let backup = dir.path().join("a.bak");
    assert_eq!(exec(&["backup", s(&image), s(&backup)]).code, 0);

    let mut bytes = fs::read(&backup).unwrap();
    bytes[100_000] ^= 0xFF;
    fs::write(&backup, bytes).unwrap();

    let target = dir.path().join("t.img");
    fs::copy(&image, &target).unwrap();
    let before = fs::read(&target).unwrap();
    let r = exec(&["restore", s(&backup), s(&target), "--yes"]);
    assert_eq!(r.code, 1);
    assert!(r.err.contains("checksum"), "{}", r.err);
    assert_eq!(fs::read(&target).unwrap(), before);
}

#[test]
fn restore_to_a_smaller_drive_is_refused() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    let backup = dir.path().join("a.bak");
    assert_eq!(exec(&["backup", s(&image), s(&backup)]).code, 0);

    let small = dir.path().join("small.img");
    assert_eq!(exec(&["new-image", s(&small), "--size", "32M", "--partition"]).code, 0);
    let r = exec(&["restore", s(&backup), s(&small), "--yes"]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("at least as big"));
}

#[test]
fn a_target_that_does_not_exist_says_how_to_name_one() {
    let r = exec(&["ls", "no-such-file.img"]);
    assert_eq!(r.code, 1);
    assert!(r.err.contains("Give a disk like disk:3"));
}

#[test]
fn an_unknown_partition_lists_the_real_ones() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("hdd.img");
    assert_eq!(exec(&["new-image", s(&path), "--size", "6G"]).code, 0);

    // on a full drive there's more than one volume, so the partition has to be named
    let r = exec(&["ls", s(&path)]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("say which partition"));

    let r = exec(&["ls", s(&path), "content"]);
    assert_eq!(r.code, 0, "{}", r.err);
    let r = exec(&["ls", s(&path), "syscache"]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("isn't a FATX partition"));
}

// ---- the changes file (--diff) ----

#[test]
fn diff_keeps_every_change_off_the_image() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    let tree = local_tree(&dir);
    let changes = dir.path().join("changes.fxdiff");
    let before = fs::read(&image).unwrap();

    // everything that writes, through the changes file. put goes inside a folder that exists
    assert_eq!(exec(&["mkdir", s(&image), "\\Games", "--diff", s(&changes)]).code, 0);
    let r = exec(&["put", s(&image), s(&tree), "\\Games", "--diff", s(&changes)]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("the drive itself isn't touched"), "{}", r.out);
    assert_eq!(
        exec(&["mkdir", s(&image), "\\Extra\\Deep", "--diff", s(&changes)]).code,
        0
    );
    assert_eq!(
        exec(&[
            "mv",
            s(&image),
            "\\Games\\Game\\empty.dat",
            "\\moved.dat",
            "--diff",
            s(&changes)
        ])
        .code,
        0
    );
    assert_eq!(exec(&["label", s(&image), "Tried", "--diff", s(&changes)]).code, 0);
    assert_eq!(fs::read(&image).unwrap(), before, "the image changed");

    // the changes can be seen through the file, and only through it
    let r = exec(&["ls", s(&image), "\\Games\\Game", "--diff", s(&changes)]);
    assert!(r.out.contains("big.bin") && r.out.contains("sub\\"), "{}", r.out);
    assert!(
        exec(&["ls", s(&image), "\\", "--diff", s(&changes)])
            .out
            .contains("moved.dat")
    );
    assert_eq!(exec(&["label", s(&image), "--diff", s(&changes)]).out.trim(), "Tried");
    assert_eq!(exec(&["label", s(&image)]).out.trim(), "Test");
    assert!(!exec(&["ls", s(&image), "\\"]).out.contains("Games"));

    // what comes back out is what went in
    let back = dir.path().join("back");
    let r = exec(&["get", s(&image), "\\Games\\Game", s(&back), "--diff", s(&changes)]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert_eq!(
        fs::read(back.join("big.bin")).unwrap(),
        fs::read(tree.join("big.bin")).unwrap()
    );
    assert_eq!(fs::read(back.join("sub").join("small.txt")).unwrap(), b"hello xbox");

    // checking, repairing and removing also go through it
    assert_eq!(exec(&["fsck", s(&image), "--fix", "--diff", s(&changes)]).code, 0);
    assert_eq!(exec(&["rm", s(&image), "\\Games", "-r", "--diff", s(&changes)]).code, 0);
    let r = exec(&["fsck", s(&image), "--diff", s(&changes)]);
    assert!(r.out.contains("Clean."), "{}", r.out);
    assert_eq!(fs::read(&image).unwrap(), before, "the image changed");
}

#[test]
fn diff_can_be_reviewed_applied_with_backup_and_discarded() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "apply.img");
    let changes = dir.path().join("apply.fxdiff");
    let backup = dir.path().join("pre-apply.img");
    let file = dir.path().join("save.bin");
    fs::write(&file, b"savedata").unwrap();

    assert_eq!(exec(&["mkdir", s(&image), "\\Saved", "--diff", s(&changes)]).code, 0);
    assert_eq!(
        exec(&["put", s(&image), s(&file), "\\Saved", "--diff", s(&changes)]).code,
        0
    );
    let review = exec(&["diff", "list", s(&image), "--diff", s(&changes)]);
    assert_eq!(review.code, 0, "{}{}", review.out, review.err);
    assert!(review.out.contains("+ \\Saved"), "{}", review.out);
    assert!(review.out.contains("save.bin"), "{}", review.out);

    // An overlay is bound to the full raw image; applying only a partition slice would
    // still write every changed raw block, so reject slice options before creating a backup.
    let before_apply = fs::read(&image).unwrap();
    let rejected_slice = exec(&[
        "diff",
        "apply",
        s(&image),
        s(&changes),
        s(&backup),
        "--offset",
        "0",
        "--yes",
    ]);
    assert_ne!(rejected_slice.code, 0);
    assert!(rejected_slice.err.contains("complete device"), "{}", rejected_slice.err);
    assert_eq!(fs::read(&image).unwrap(), before_apply);
    assert!(!backup.exists());

    let applied = exec(&["diff", "apply", s(&image), s(&changes), s(&backup), "--yes"]);
    assert_eq!(applied.code, 0, "{}{}", applied.out, applied.err);
    assert!(backup.exists());
    assert!(Path::new(&format!("{}.sha256", s(&backup))).exists());
    let extracted = dir.path().join("restored-save.bin");
    let r = exec(&["get", s(&image), "\\Saved\\save.bin", s(&extracted)]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert_eq!(fs::read(&extracted).unwrap(), b"savedata");

    let discarded = exec(&["diff", "discard", s(&changes), "--yes"]);
    assert_eq!(discarded.code, 0, "{}{}", discarded.out, discarded.err);
    assert!(!changes.exists());
}

#[test]
fn changes_follow_an_image_that_was_moved_or_renamed() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    let changes = dir.path().join("c.fxdiff");
    let backup = dir.path().join("before.img");
    assert_eq!(exec(&["mkdir", s(&image), "\\Moved", "--diff", s(&changes)]).code, 0);

    // a copy of it is the same as far as what is stored goes, so the changes fit it as well
    let copy = dir.path().join("copy.img");
    fs::copy(&image, &copy).unwrap();
    let on_copy = exec(&["diff", "list", s(&copy), "--diff", s(&changes)]);
    assert_eq!(on_copy.code, 0, "{}{}", on_copy.out, on_copy.err);
    assert!(on_copy.out.contains("Described differently"), "{}", on_copy.out);
    fs::remove_file(&copy).unwrap();

    // somewhere else, under another name: the same image, so the changes still fit
    let moved = dir.path().join("Backup of my drive.img");
    fs::rename(&image, &moved).unwrap();
    let review = exec(&["diff", "list", s(&moved), "--diff", s(&changes)]);
    assert_eq!(review.code, 0, "{}{}", review.out, review.err);
    assert!(review.out.contains("+ \\Moved"), "{}", review.out);
    // it says so, and says where they were made
    assert!(review.out.contains("Made for: Backup file"), "{}", review.out);
    assert!(review.out.contains("a.img"), "{}", review.out);
    assert!(review.out.contains("Used with: Backup file"), "{}", review.out);
    assert!(review.out.contains("Backup of my drive.img"), "{}", review.out);
    assert!(review.out.contains("Described differently"), "{}", review.out);

    // and they can be applied from where the image is now, saying the same before it writes
    let applied = exec(&["diff", "apply", s(&moved), s(&changes), s(&backup), "--yes"]);
    assert_eq!(applied.code, 0, "{}{}", applied.out, applied.err);
    assert!(applied.out.contains("Made for: Backup file"), "{}", applied.out);
    assert!(exec(&["ls", s(&moved), "\\"]).out.contains("Moved"));

    // a file kept where it was made doesn't mention anything
    let again = dir.path().join("d.fxdiff");
    assert_eq!(exec(&["mkdir", s(&moved), "\\Second", "--diff", s(&again)]).code, 0);
    let plain = exec(&["diff", "list", s(&moved), "--diff", s(&again)]);
    assert!(plain.out.contains("Made for: Backup file"), "{}", plain.out);
    assert!(!plain.out.contains("Described differently"), "{}", plain.out);
}

/// A drive that stops taking writes after a few, as when the power goes.
struct PowerCut {
    inner: fx_core::device::FileDevice,
    writes_left: std::sync::atomic::AtomicIsize,
}

impl fx_core::device::BlockDevice for PowerCut {
    fn name(&self) -> &str {
        "power-cut"
    }
    fn len(&self) -> u64 {
        self.inner.len()
    }
    fn can_write(&self) -> bool {
        true
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        self.inner.read_at(offset, buf)
    }
    fn write_at(&self, offset: u64, data: &[u8]) -> std::io::Result<()> {
        if self.writes_left.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) <= 0 {
            return Err(std::io::Error::other("the power went"));
        }
        self.inner.write_at(offset, data)
    }
    fn flush(&self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

#[test]
fn applying_changes_that_were_interrupted_goes_on_where_it_stopped() {
    use fx_core::device::{Device, FileDevice};
    use fx_core::overlay::OverlayDevice;

    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    // enough files for the changes to be in many blocks
    let tree = dir.path().join("tree");
    fs::create_dir_all(&tree).unwrap();
    for n in 0..6 {
        fs::write(tree.join(format!("file{n}.bin")), vec![n as u8 + 1; 50_000]).unwrap();
    }
    let changes = dir.path().join("c.fxdiff");
    assert_eq!(
        exec(&["put", s(&image), s(&tree), "\\Many", "--diff", s(&changes)]).code,
        0
    );

    // the power goes while they are being written
    let base: Device = std::sync::Arc::new(FileDevice::open(&image, false).unwrap());
    let identity = fx_platform::image_drive_identity(&image, base.len(), base.sector_size());
    let overlay = OverlayDevice::open_read_only_with_drive(base.clone(), &changes, &identity).unwrap();
    assert!(overlay.changed_count() > 6);
    let cut = PowerCut {
        inner: FileDevice::open(&image, true).unwrap(),
        writes_left: std::sync::atomic::AtomicIsize::new(3),
    };
    assert!(overlay.apply_to(&cut).is_err());
    drop((overlay, cut, base));

    // looking through the changes says the drive is half way, and shows them as they will be
    let review = exec(&["diff", "list", s(&image), "--diff", s(&changes)]);
    assert_eq!(review.code, 0, "{}{}", review.out, review.err);
    assert!(review.out.contains("3 of"), "{}", review.out);
    assert!(review.out.contains("already written to the drive"), "{}", review.out);
    assert!(review.out.contains("file5.bin"), "{}", review.out);

    // applying again goes on from there, and the backup is of the drive as it is now
    let backup = dir.path().join("half.img");
    let done = exec(&["diff", "apply", s(&image), s(&changes), s(&backup), "--yes"]);
    assert_eq!(done.code, 0, "{}{}", done.out, done.err);
    assert!(
        done.out.contains("continues where the interrupted attempt stopped"),
        "{}",
        done.out
    );
    assert!(done.out.contains("Applied and checked successfully"), "{}", done.out);
    let listing = exec(&["ls", s(&image), "\\Many"]);
    for n in 0..6 {
        assert!(listing.out.contains(&format!("file{n}.bin")), "{}", listing.out);
    }
    let check = exec(&["fsck", s(&image)]);
    assert_eq!(check.code, 0, "{}{}", check.out, check.err);

    // the content is what was put, byte for byte
    let copy = dir.path().join("copy");
    assert_eq!(exec(&["get", s(&image), "\\Many", s(&copy)]).code, 0);
    for n in 0..6 {
        assert_eq!(
            fs::read(copy.join(format!("file{n}.bin"))).unwrap(),
            vec![n as u8 + 1; 50_000]
        );
    }

    // a second time there is nothing left to apply, and it says so
    let again = exec(&[
        "diff",
        "apply",
        s(&image),
        s(&changes),
        s(&dir.path().join("again.img")),
        "--yes",
    ]);
    let said = format!("{}{}", again.out, again.err);
    assert!(said.contains("already"), "{said}");
    assert!(!dir.path().join("again.img").exists(), "a backup was made for nothing");
}

#[test]
fn looking_through_changes_can_be_stopped() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    let tree = dir.path().join("tree");
    fs::create_dir_all(&tree).unwrap();
    fs::write(tree.join("a.bin"), vec![1u8; 100_000]).unwrap();
    let changes = dir.path().join("c.fxdiff");
    assert_eq!(
        exec(&["put", s(&image), s(&tree), "\\X", "--diff", s(&changes)]).code,
        0
    );

    let args: Vec<String> = ["diff", "list", s(&image), "--diff", s(&changes)]
        .iter()
        .map(|a| a.to_string())
        .collect();
    let cancel = Cancel::new();
    cancel.cancel();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut stdin = Cursor::new(Vec::new());
    let code = {
        let mut ctx = Context {
            out: &mut out,
            err: &mut err,
            input: &mut stdin,
            cancel,
        };
        run(&args, &mut ctx)
    };
    assert_eq!(code, 130, "{}", String::from_utf8_lossy(&err));
    assert!(
        !String::from_utf8_lossy(&out).contains("Changes in"),
        "it listed things after being stopped"
    );
}

/// The entry of `\\A\\B` made to point at the cluster of `\\A`, which is what `fsck` calls a cluster
/// that is used by another file or loops back, and what a folder that goes on for ever is.
fn make_b_lead_back_to_a(image: &Path) {
    use std::io::{Read, Seek, SeekFrom, Write};
    let mut file = fs::OpenOptions::new().read(true).write(true).open(image).unwrap();
    let mut head = vec![0u8; 1 << 20];
    file.read_exact(&mut head).unwrap();
    let entry = |name: u8| head.windows(3).position(|window| window == [1, 0x10, name]).unwrap();
    let (a, b) = (entry(b'A'), entry(b'B'));
    let a_cluster = head[a + 0x2C..a + 0x30].to_vec();
    file.seek(SeekFrom::Start((b + 0x2C) as u64)).unwrap();
    file.write_all(&a_cluster).unwrap();
}

fn count_folders(root: &Path) -> usize {
    fs::read_dir(root)
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| entry.path().is_dir())
                .map(|entry| 1 + count_folders(&entry.path()))
                .sum()
        })
        .unwrap_or(0)
}

#[test]
fn get_does_not_go_round_a_folder_that_leads_back_to_one_above_it() {
    let dir = tempfile::tempdir().unwrap();
    let image = volume_image(&dir, "loop.img");
    let file = dir.path().join("f.txt");
    fs::write(&file, b"data worth keeping").unwrap();
    assert_eq!(exec(&["mkdir", s(&image), "\\A"]).code, 0);
    assert_eq!(exec(&["mkdir", s(&image), "\\A\\B"]).code, 0);
    assert_eq!(exec(&["put", s(&image), s(&file), "\\A"]).code, 0);
    make_b_lead_back_to_a(&image);
    assert!(exec(&["fsck", s(&image)]).out.contains("loops back"));

    let out = dir.path().join("out");
    let r = exec(&["get", s(&image), "\\A", s(&out)]);
    // what can be copied is, once, and what can't is said, and there is a failure to see
    assert_eq!(r.code, 1, "{}{}", r.out, r.err);
    assert!(
        format!("{}{}", r.out, r.err).contains("leads back to a folder that was already copied"),
        "{}{}",
        r.out,
        r.err
    );
    assert_eq!(fs::read(out.join("f.txt")).unwrap(), b"data worth keeping");
    assert!(!out.join("B").exists());
    assert_eq!(count_folders(&out), 0);
}

/// What the versions before the sector size stopped counting wrote in the header of a changes file
/// to tie it to a drive: a hash of the key, the length, the sector size and what is stored at five
/// places, which were multiples of the sector size. Worked out here on its own, so that what the
/// test says about those files doesn't depend on the code it is checking.
fn identity_of_earlier_versions(image: &std::path::Path, key: &str) -> [u8; 32] {
    use std::io::{Read, Seek, SeekFrom};

    let length = fs::metadata(image).unwrap().len();
    let sector = 512u64;
    let sample = length.min(64 * 1024);
    let last = length - sample;
    let mut places = Vec::new();
    for at in [0, length / 4, length / 2, length / 4 * 3, last] {
        let at = (at / sector * sector).min(last);
        if !places.contains(&at) {
            places.push(at);
        }
    }
    let mut hasher = sha2::Sha256::new();
    hasher.update(b"freeXplorer-rs device identity v2\0");
    hasher.update(key.as_bytes());
    hasher.update(length.to_le_bytes());
    hasher.update((sector as u32).to_le_bytes());
    let mut file = fs::File::open(image).unwrap();
    for at in places {
        let count = (length - at).min(sample) as usize;
        let mut bytes = vec![0u8; count];
        file.seek(SeekFrom::Start(at)).unwrap();
        file.read_exact(&mut bytes).unwrap();
        hasher.update(at.to_le_bytes());
        hasher.update((count as u64).to_le_bytes());
        hasher.update(&bytes);
    }
    hasher.finalize().into()
}

#[test]
fn changes_made_by_an_earlier_version_still_open_where_the_image_was() {
    use fx_core::device::{Device, FileDevice};
    use fx_core::overlay::OverlayDevice;

    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    let changes = dir.path().join("old.fxdiff");
    // the header an earlier version wrote: tied to the path the image had, and to the sector size
    // the way those versions did it
    let device: Device = std::sync::Arc::new(FileDevice::open(&image, false).unwrap());
    let earlier = fx_platform::image_identity(&image, device.len(), device.sector_size());
    OverlayDevice::open_with_identity(device, &changes, &earlier).unwrap();
    let mut header = fs::read(&changes).unwrap();
    header[24..56].copy_from_slice(&identity_of_earlier_versions(&image, &earlier));
    let checksum: [u8; 32] = sha2::Sha256::digest(&header[..56]).into();
    header[56..88].copy_from_slice(&checksum);
    fs::write(&changes, &header).unwrap();

    let review = exec(&["diff", "list", s(&image), "--diff", s(&changes)]);
    assert_eq!(review.code, 0, "{}{}", review.out, review.err);
    assert!(review.out.contains("No file or folder changes found"), "{}", review.out);
    // it never said anything about its drive, so there is nothing to show
    assert!(!review.out.contains("Made for"), "{}", review.out);

    // moved, it can't be told from another drive's: refused, as it always was
    let moved = dir.path().join("moved.img");
    fs::rename(&image, &moved).unwrap();
    let refused = exec(&["diff", "list", s(&moved), "--diff", s(&changes)]);
    assert_ne!(refused.code, 0);
    assert!(refused.err.contains("different drive/image"), "{}", refused.err);
}

#[test]
fn a_changes_file_for_another_image_is_still_refused() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    let other = volume_image(&dir, "b.img");
    let changes = dir.path().join("c.fxdiff");
    assert_eq!(exec(&["mkdir", s(&image), "\\Mine", "--diff", s(&changes)]).code, 0);
    // two images of the same size, formatted the same way, written at different moments: the
    // names don't matter any more, what is stored on them does
    fs::write(dir.path().join("marker.bin"), vec![7u8; 100_000]).unwrap();
    assert_eq!(
        exec(&["put", s(&other), s(&dir.path().join("marker.bin")), "\\"]).code,
        0
    );
    let r = exec(&["diff", "list", s(&other), "--diff", s(&changes)]);
    assert_ne!(r.code, 0, "{}{}", r.out, r.err);
}

#[test]
fn a_read_only_image_can_still_be_tried_out_through_diff() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    let changes = dir.path().join("c.fxdiff");
    let mut permissions = fs::metadata(&image).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&image, permissions).unwrap();

    let r = exec(&["mkdir", s(&image), "\\Works", "--diff", s(&changes)]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(exec(&["ls", s(&image), "--diff", s(&changes)]).out.contains("Works"));

    let mut permissions = fs::metadata(&image).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(&image, permissions).unwrap();
}

#[test]
fn diff_is_refused_where_it_would_do_harm_or_make_no_sense() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    let other = volume_image(&dir, "b.img");
    let changes = dir.path().join("c.fxdiff");
    let before = fs::read(&image).unwrap();

    // reading with a changes file that was never made isn't going to make one up
    let r = exec(&["ls", s(&image), "--diff", s(&changes)]);
    assert_eq!(r.code, 1);
    assert!(r.err.contains("doesn't exist yet"), "{}", r.err);
    assert!(!changes.exists());

    // the image can't be its own changes file
    let r = exec(&["mkdir", s(&image), "\\x", "--diff", s(&image)]);
    assert_eq!(r.code, 2, "{}", r.err);
    assert_eq!(fs::read(&image).unwrap(), before);

    // changes made for one image don't go onto another
    assert_eq!(exec(&["mkdir", s(&image), "\\x", "--diff", s(&changes)]).code, 0);
    let r = exec(&["ls", s(&other), "--diff", s(&changes)]);
    assert_eq!(r.code, 1);
    assert!(r.err.contains("different drive"), "{}", r.err);

    // not a changes file at all
    let junk = dir.path().join("junk");
    fs::write(&junk, vec![9u8; 10_000]).unwrap();
    assert_eq!(exec(&["ls", s(&image), "--diff", s(&junk)]).code, 1);
    assert_eq!(fs::read(&junk).unwrap(), vec![9u8; 10_000]);
}

// ---- label ----

#[test]
fn label_shows_sets_and_clears() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    assert_eq!(exec(&["label", s(&image)]).out.trim(), "Test");

    let r = exec(&["label", s(&image), "Xbox Games"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert_eq!(exec(&["label", s(&image)]).out.trim(), "Xbox Games");
    assert!(exec(&["info", s(&image)]).out.contains("\"Xbox Games\""));
    assert_eq!(exec(&["fsck", s(&image)]).code, 0);

    // the partition may be named first
    assert_eq!(exec(&["label", s(&image), "image", "Named"]).code, 0);
    assert_eq!(exec(&["label", s(&image), "image"]).out.trim(), "Named");

    assert_eq!(exec(&["label", s(&image), "--clear"]).code, 0);
    assert_eq!(exec(&["label", s(&image)]).out.trim(), "(no label)");

    let r = exec(&["label", s(&image), "a label that is far too long"]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("15 characters"));
    let r = exec(&["label", s(&image), "one", "two"]);
    assert_eq!(r.code, 2);
}

// ---- --offset and --size ----

#[test]
fn offset_and_size_open_a_partition_inside_a_drive() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("hdd.img");
    assert_eq!(exec(&["new-image", s(&path), "--size", "6G"]).code, 0);
    let tree = local_tree(&dir);
    assert_eq!(exec(&["put", s(&path), "content", s(&tree), "\\"]).code, 0);

    // the Content partition by hand, which is where a console puts it
    let r = exec(&["ls", s(&path), "--offset", "0x130EB0000", "\\Game"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("big.bin"), "{}", r.out);
    let r = exec(&["info", s(&path), "--offset", "0x130EB0000"]);
    assert!(r.out.contains("single FATX partition image"), "{}", r.out);
    assert!(r.out.contains("partition at 0x130EB0000"), "{}", r.out);

    // with the size spelled out
    let length = fs::metadata(&path).unwrap().len() - 0x1_30EB_0000;
    let r = exec(&[
        "ls",
        s(&path),
        "--offset",
        "0x130EB0000",
        "--size",
        &length.to_string(),
        "\\Game",
    ]);
    assert!(r.out.contains("big.bin"), "{}", r.out);

    // and writing through it lands where it should
    assert_eq!(
        exec(&["mkdir", s(&path), "\\ByHand", "--offset", "0x130EB0000"]).code,
        0
    );
    assert!(exec(&["ls", s(&path), "content", "\\"]).out.contains("ByHand"));
    assert_eq!(exec(&["fsck", s(&path), "content"]).code, 0);
}

#[test]
fn offset_and_size_that_make_no_sense_are_refused() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    let len = fs::metadata(&image).unwrap().len();

    let r = exec(&["ls", s(&image), "--offset", "0x1000"]);
    assert_eq!(r.code, 1);
    assert!(r.err.contains("no XTAF or FATX signature"), "{}", r.err);

    let r = exec(&["ls", s(&image), "--offset", &(len + 4096).to_string()]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("past the end"), "{}", r.err);

    let r = exec(&["ls", s(&image), "--size", &(len * 2).to_string()]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("don't fit"), "{}", r.err);

    assert_eq!(exec(&["ls", s(&image), "--offset", "banana"]).code, 2);
    assert_eq!(exec(&["ls", s(&image), "--size", "0"]).code, 2);
}

// ---- --cutname ----

#[test]
fn cutname_stores_long_names_and_finds_them_by_the_long_name() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    let source = dir.path().join("games");
    let usa = "A Very Long Game Title That Goes On And On Forever (USA)";
    let eur = "A Very Long Game Title That Goes On And On Forever (EUR)";
    let file = "default_with_a_really_long_filename_for_testing.xex";
    for (region, text) in [(usa, "one"), (eur, "two")] {
        fs::create_dir_all(source.join(region)).unwrap();
        fs::write(source.join(region).join(file), text).unwrap();
    }

    // refused without it, said so, nothing stored
    let r = exec(&["put", s(&image), s(&source), "\\"]);
    assert_eq!(r.code, 1);
    assert!(r.err.contains("isn't a name FATX can store"), "{}", r.err);

    let r = exec(&["put", s(&image), s(&source), "\\", "--cutname"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("stored as"), "{}", r.out);

    // two titles that only differ after the cut stay two folders
    let listing = exec(&["ls", s(&image), "\\games"]).out;
    let folders: Vec<&str> = listing.lines().collect();
    assert_eq!(folders.len(), 2, "{listing}");
    assert!(folders.iter().all(|f| f.trim_end_matches('\\').chars().count() <= 42));

    // the long path works while --cutname is on, and not when it isn't
    let long_path = format!("\\games\\{usa}\\{file}");
    assert_eq!(exec(&["ls", s(&image), &long_path, "--cutname"]).code, 0);
    assert_eq!(exec(&["ls", s(&image), &long_path]).code, 1);

    let back = dir.path().join("back.xex");
    let r = exec(&[
        "get",
        s(&image),
        &format!("\\games\\{eur}\\{file}"),
        s(&back),
        "--cutname",
    ]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert_eq!(fs::read(&back).unwrap(), b"two");
    assert_eq!(exec(&["fsck", s(&image)]).code, 0);
}

// ---- mount options that can be checked without mounting ----

#[test]
fn mount_options_are_checked_before_anything_is_touched() {
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "a.img");
    let before = fs::read(&image).unwrap();
    #[cfg(not(windows))]
    {
        let check_usage = |args: &[&str], wants: &str| {
            let mut full = vec!["mount", s(&image)];
            full.extend(args.iter().copied());
            let r = exec(&full);
            assert_eq!(r.code, 2, "{args:?}: {}{}", r.out, r.err);
            assert!(r.err.contains(wants), "{args:?}: {}", r.err);
        };
        for (args, wants) in [
            (vec!["--mask", "999"], "octal"),
            (vec!["--mask", "1000"], "octal"),
            (vec!["--uid", "root"], "number"),
            (vec!["-o", "ro", "--rw"], "can't both"),
            (vec!["--background", "--hold", "5"], "--hold"),
            (vec!["--log", "x.log"], "--background"),
        ] {
            check_usage(&args, wants);
        }
    }
    #[cfg(windows)]
    {
        // These options configure POSIX/FUSE behavior and are deliberately unavailable on Windows.
        for (args, option) in [
            (vec!["--uid", "root"], "--uid"),
            (vec!["--gid", "0"], "--gid"),
            (vec!["--mask", "999"], "--mask"),
            (vec!["-o", "ro"], "--o"),
            (vec!["--background"], "--background"),
            (vec!["--daemon"], "--daemon"),
            (vec!["--log", "x.log"], "--log"),
        ] {
            let mut full = vec!["mount", s(&image)];
            full.extend(args.iter().copied());
            let r = exec(&full);
            assert_eq!(r.code, 2, "{args:?}: {}{}", r.out, r.err);
            assert!(
                r.err.contains(&format!("{option} is for Linux and macOS")),
                "{args:?}: {}",
                r.err
            );
        }
    }
    assert_eq!(fs::read(&image).unwrap(), before);
}

#[test]
fn the_new_options_are_in_the_help() {
    let help = exec(&["help"]).out;
    for word in [
        "label <target>",
        "--diff FILE",
        "--offset POS",
        "--cutname",
        "--background",
        "--mask",
    ] {
        assert!(help.contains(word), "{word} is missing from the help");
    }
}

#[test]
fn diff_discard_refuses_to_delete_an_unrelated_file() {
    let dir = TempDir::new().unwrap();
    let unrelated = dir.path().join("important.txt");
    fs::write(&unrelated, vec![b'k'; 8192]).unwrap();
    let result = exec(&["diff", "discard", s(&unrelated), "--yes"]);
    assert_ne!(result.code, 0);
    assert!(
        result.err.contains("not a recognized freeXplorer changes file"),
        "{}",
        result.err
    );
    assert_eq!(fs::read(&unrelated).unwrap(), vec![b'k'; 8192]);
}

// ---- the short partition names, memory units and devkit drives ----

fn format_inside(device: &fx_core::device::Device, offset: u64, length: u64) {
    fx_core::fatx::format(device, offset, length, &fx_core::fatx::FormatOptions::default(), |_| {}).unwrap();
}

/// a memory unit: a system partition, then a data partition where `fatx` has it
fn memory_unit_image(dir: &TempDir) -> PathBuf {
    use fx_core::device::{Device, FileDevice};
    let path = dir.path().join("unit.img");
    let length: u64 = 64 << 20;
    let data = fx_core::xbox360::layout::MEMORY_UNIT_DATA_OFFSET;
    let device: Device = std::sync::Arc::new(FileDevice::create_image(&path, length, true).unwrap());
    format_inside(&device, 0, data);
    format_inside(&device, data, length - data);
    path
}

/// a devkit drive, with its two partitions where `fatx` puts them
fn devkit_image(dir: &TempDir) -> PathBuf {
    use fx_core::device::{Device, FileDevice};
    let path = dir.path().join("devkit.img");
    let length: u64 = 4 << 30;
    let device: Device = std::sync::Arc::new(FileDevice::create_image(&path, length, true).unwrap());
    let (dashboard_start, dashboard_sectors) = (0x005B_3000u32, 0x0008_0000u32);
    let data_start = 0x0063_3000u32;
    let data_sectors = ((length - 0xC660_0000) >> 9) as u32;
    let mut header = [0u8; 24];
    header[0..4].copy_from_slice(&0x0002_0000u32.to_be_bytes());
    header[8..12].copy_from_slice(&data_start.to_be_bytes());
    header[12..16].copy_from_slice(&data_sectors.to_be_bytes());
    header[16..20].copy_from_slice(&dashboard_start.to_be_bytes());
    header[20..24].copy_from_slice(&dashboard_sectors.to_be_bytes());
    device.write_at(0, &header).unwrap();
    format_inside(
        &device,
        u64::from(dashboard_start) * 512,
        u64::from(dashboard_sectors) * 512,
    );
    format_inside(&device, u64::from(data_start) * 512, u64::from(data_sectors) * 512);
    path
}

#[test]
fn the_short_names_open_the_same_partitions_as_the_long_ones() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("hdd.img");
    assert_eq!(exec(&["new-image", s(&path), "--size", "6G"]).code, 0);
    let local = dir.path().join("hello.txt");
    fs::write(&local, b"through x2").unwrap();

    let r = exec(&["put", s(&path), "x2", s(&local), "\\hello.txt"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    for name in ["content", "x2", "X2"] {
        let r = exec(&["ls", s(&path), name, "-l"]);
        assert_eq!(r.code, 0, "{name}: {}", r.err);
        assert!(r.out.contains("hello.txt"), "{name}: {}", r.out);
    }
    for (short, long) in [("x1", "compat"), ("se1", "sysext"), ("se2", "sysext2")] {
        let short_way = exec(&["ls", s(&path), short]);
        let long_way = exec(&["ls", s(&path), long]);
        assert_eq!(
            (short_way.code, &short_way.out),
            (long_way.code, &long_way.out),
            "{short}"
        );
    }
    // a cache is a cache whatever it's called
    for short in ["sc", "gc"] {
        let r = exec(&["ls", s(&path), short]);
        assert_eq!(r.code, 2, "{short}");
        assert!(r.err.contains("isn't a FATX partition"), "{short}: {}", r.err);
    }
}

#[test]
fn a_memory_unit_image_is_recognised_and_its_partitions_open() {
    let dir = TempDir::new().unwrap();
    let image = memory_unit_image(&dir);

    let r = exec(&["info", s(&image)]);
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(r.out.contains("Xbox 360 memory unit"), "{}", r.out);
    assert!(r.out.contains("syscache") && r.out.contains("content"), "{}", r.out);

    // two volumes, so the partition has to be named
    let r = exec(&["ls", s(&image)]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("say which partition"), "{}", r.err);

    let local = dir.path().join("save.bin");
    fs::write(&local, vec![0x42u8; 100_000]).unwrap();
    let r = exec(&["put", s(&image), "x2", s(&local), "\\save.bin"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    let r = exec(&["put", s(&image), "sc", s(&local), "\\system.bin"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);

    let r = exec(&["ls", s(&image), "content"]);
    assert!(r.out.contains("save.bin") && !r.out.contains("system.bin"), "{}", r.out);
    let r = exec(&["ls", s(&image), "syscache"]);
    assert!(r.out.contains("system.bin") && !r.out.contains("save.bin"), "{}", r.out);

    // a folder that exists is where a single file goes, under its own name
    let out = dir.path().join("out");
    fs::create_dir(&out).unwrap();
    let r = exec(&["get", s(&image), "x2", "\\save.bin", s(&out), "--quiet"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert_eq!(fs::read(out.join("save.bin")).unwrap(), vec![0x42u8; 100_000]);

    for partition in ["x2", "sc"] {
        let r = exec(&["fsck", s(&image), partition]);
        assert_eq!(r.code, 0, "{partition}: {}", r.out);
        assert!(r.out.contains("Clean."), "{partition}: {}", r.out);
    }
}

#[test]
fn a_devkit_image_is_recognised_and_its_partitions_open() {
    let dir = TempDir::new().unwrap();
    let image = devkit_image(&dir);

    let r = exec(&["info", s(&image)]);
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(r.out.contains("Xbox 360 devkit drive"), "{}", r.out);
    assert!(r.out.contains("dashboard") && r.out.contains("content"), "{}", r.out);

    let local = dir.path().join("file.bin");
    fs::write(&local, vec![0x7Eu8; 50_000]).unwrap();
    // the dashboard is named in full, by its short name, and in capitals
    for (n, name) in ["dashboard", "xdv", "XDV"].into_iter().enumerate() {
        let r = exec(&["put", s(&image), name, s(&local), &format!("\\from_{n}.bin")]);
        assert_eq!(r.code, 0, "{name}: {}{}", r.out, r.err);
    }
    let r = exec(&["put", s(&image), "x2", s(&local), "\\data.bin"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);

    let r = exec(&["ls", s(&image), "dashboard"]);
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(
        ["from_0.bin", "from_1.bin", "from_2.bin"]
            .iter()
            .all(|f| r.out.contains(f)),
        "{}",
        r.out
    );
    assert!(!r.out.contains("data.bin"), "{}", r.out);
    let r = exec(&["ls", s(&image), "content"]);
    assert!(r.out.contains("data.bin") && !r.out.contains("from_0.bin"), "{}", r.out);

    for partition in ["dashboard", "content"] {
        let r = exec(&["fsck", s(&image), partition]);
        assert_eq!(r.code, 0, "{partition}: {}", r.out);
        assert!(r.out.contains("Clean."), "{partition}: {}", r.out);
    }

    // a name that isn't one of the two lists what is there
    let r = exec(&["ls", s(&image), "compat"]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("dashboard") && r.err.contains("content"), "{}", r.err);
}

// ---- fsck --fix ----

/// Where the directory entry of a file in the root folder starts, found by its name. It isn't
/// the first one: a volume with a label already has an entry for that.
fn root_entry(device: &fx_core::device::Device, root_cluster_offset: u64, name: &str) -> u64 {
    let mut raw = vec![0u8; 64 * 64];
    device.read_at(root_cluster_offset, &mut raw).unwrap();
    let slot = (0..64)
        .find(|&i| raw[i * 64] as usize == name.len() && &raw[i * 64 + 2..i * 64 + 2 + name.len()] == name.as_bytes())
        .unwrap_or_else(|| panic!("there is no entry called {name}"));
    root_cluster_offset + slot as u64 * 64
}

/// An image where one file's entry was taken out of the directory, which leaves its clusters
/// used and belonging to nothing. Gives the image and what was in the file.
fn leaked_image(dir: &TempDir) -> (PathBuf, Vec<u8>) {
    use fx_core::device::{Device, FileDevice};
    use fx_core::fatx::FatxVolume;
    let path = volume_image(dir, "leaked.img");
    let device: Device = std::sync::Arc::new(FileDevice::open(&path, true).unwrap());
    let mut volume = FatxVolume::open(device.clone(), true).unwrap();
    let root = volume.root();
    let lost = volume.create_file(root, "lost.bin").unwrap();
    let data: Vec<u8> = (0..40_000).map(|i| (i % 251) as u8).collect();
    volume.write(lost, 0, &data).unwrap();
    volume.flush().unwrap();
    let root_at = volume.geometry().cluster_offset(volume.info(root).first_cluster);
    drop(volume);
    device
        .write_at(root_entry(&device, root_at, "lost.bin"), &[0xE5])
        .unwrap();
    (path, data)
}

#[test]
fn fsck_without_fix_only_looks() {
    let dir = TempDir::new().unwrap();
    let (image, _) = leaked_image(&dir);
    let before = fs::read(&image).unwrap();
    let r = exec(&["fsck", s(&image)]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("belong to nothing"), "{}", r.out);
    assert!(r.out.contains("--fix can go through them"), "{}", r.out);
    assert_eq!(fs::read(&image).unwrap(), before);
}

#[test]
fn fsck_fix_moves_leaked_clusters_to_a_folder_when_the_default_answer_is_taken() {
    let dir = TempDir::new().unwrap();
    let (image, data) = leaked_image(&dir);
    // an empty line is the answer that is offered
    let r = exec_with_input(&["fsck", s(&image), "--fix"], "\n");
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("belong to nothing"), "{}", r.out);
    assert!(r.out.contains("lost_found as 1 file? [Y/n]"), "{}", r.out);
    assert!(r.out.contains("moved"), "{}", r.out);
    assert!(r.out.contains("FILE000"), "{}", r.out);
    assert!(r.out.contains("Clean."), "{}", r.out);

    let listing = exec(&["ls", s(&image), "\\lost_found"]);
    assert!(listing.out.contains("FILE000"), "{}", listing.out);
    let out = dir.path().join("out");
    fs::create_dir(&out).unwrap();
    let r = exec(&["get", s(&image), "\\lost_found\\FILE000", s(&out), "--quiet"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    let found = fs::read(out.join("FILE000")).unwrap();
    assert!(found.len() >= data.len());
    assert_eq!(&found[..data.len()], &data[..]);
    assert!(exec(&["fsck", s(&image)]).out.contains("Clean."));
}

#[test]
fn fsck_fix_changes_nothing_that_is_answered_no() {
    let dir = TempDir::new().unwrap();
    let (image, _) = leaked_image(&dir);
    let before = fs::read(&image).unwrap();
    // no to moving them, and no to releasing them instead
    let r = exec_with_input(&["fsck", s(&image), "--fix"], "n\nn\n");
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("Release"), "{}", r.out);
    assert!(r.out.contains("left 1 problem as it was"), "{}", r.out);
    assert_eq!(fs::read(&image).unwrap(), before, "the image changed");
}

#[test]
fn fsck_fix_with_no_answer_at_all_leaves_everything_as_it_is() {
    let dir = TempDir::new().unwrap();
    let (image, _) = leaked_image(&dir);
    let before = fs::read(&image).unwrap();
    let r = exec_with_input(&["fsck", s(&image), "--fix"], "");
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("no answer, left as it is"), "{}", r.out);
    assert_eq!(fs::read(&image).unwrap(), before, "the image changed");
}

#[test]
fn fsck_fix_asks_again_when_the_answer_isnt_understood() {
    let dir = TempDir::new().unwrap();
    let (image, _) = leaked_image(&dir);
    let r = exec_with_input(&["fsck", s(&image), "--fix"], "maybe\ny\n");
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("Answer y or n."), "{}", r.out);
    assert!(r.out.contains("Clean."), "{}", r.out);
}

#[test]
fn fsck_fix_no_shows_what_would_be_asked_and_changes_nothing() {
    let dir = TempDir::new().unwrap();
    let (image, _) = leaked_image(&dir);
    let before = fs::read(&image).unwrap();
    for flag in ["--no", "-n"] {
        let r = exec(&["fsck", s(&image), "--fix", flag]);
        assert_eq!(r.code, 0, "{flag}: {}{}", r.out, r.err);
        assert!(
            r.out.contains("lost_found as 1 file? [Y/n] n (--no)"),
            "{flag}: {}",
            r.out
        );
        // the other ways out aren't listed, there's nobody to say no to them
        assert!(!r.out.contains("Release"), "{flag}: {}", r.out);
        assert_eq!(fs::read(&image).unwrap(), before, "{flag}: the image changed");
    }
}

#[test]
fn fsck_fix_auto_and_yes_both_move_the_leaked_clusters_and_ask_nothing() {
    for flag in ["--auto", "-a", "--yes", "-y"] {
        let dir = TempDir::new().unwrap();
        let (image, data) = leaked_image(&dir);
        let r = exec(&["fsck", s(&image), "--fix", flag]);
        assert_eq!(r.code, 0, "{flag}: {}{}", r.out, r.err);
        assert!(r.out.contains("lost_found as 1 file? [Y/n] y"), "{flag}: {}", r.out);
        assert!(r.out.contains("Clean."), "{flag}: {}", r.out);
        let out = dir.path().join("out");
        fs::create_dir(&out).unwrap();
        assert_eq!(
            exec(&["get", s(&image), "\\lost_found\\FILE000", s(&out), "--quiet"]).code,
            0
        );
        assert_eq!(
            &fs::read(out.join("FILE000")).unwrap()[..data.len()],
            &data[..],
            "{flag}"
        );
    }
}

#[test]
fn fsck_fix_repairs_a_size_that_asks_for_more_than_the_chain_has() {
    use fx_core::device::{Device, FileDevice};
    use fx_core::fatx::FatxVolume;
    let dir = TempDir::new().unwrap();
    let image = volume_image(&dir, "size.img");
    let device: Device = std::sync::Arc::new(FileDevice::open(&image, true).unwrap());
    let mut volume = FatxVolume::open(device.clone(), true).unwrap();
    let root = volume.root();
    let file = volume.create_file(root, "f.bin").unwrap();
    let data: Vec<u8> = (0..10_000).map(|i| (i % 251) as u8).collect();
    volume.write(file, 0, &data).unwrap();
    volume.flush().unwrap();
    let root_at = volume.geometry().cluster_offset(volume.info(root).first_cluster);
    drop(volume);
    // the size is the 32 bit number at 0x30 of the entry, big endian
    let entry = root_entry(&device, root_at, "f.bin");
    device.write_at(entry + 0x30, &50_000_000u32.to_be_bytes()).unwrap();
    drop(device);

    let broken = exec(&["fsck", s(&image)]);
    assert_eq!(broken.code, 1, "{}{}", broken.out, broken.err);
    assert!(broken.out.contains("\\f.bin: size needs"), "{}", broken.out);

    let r = exec(&["fsck", s(&image), "--fix", "--auto"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("Set its size to"), "{}", r.out);
    assert!(r.out.contains("put right 1 problem"), "{}", r.out);
    assert!(r.out.contains("Clean."), "{}", r.out);
    let out = dir.path().join("out");
    fs::create_dir(&out).unwrap();
    assert_eq!(exec(&["get", s(&image), "\\f.bin", s(&out), "--quiet"]).code, 0);
    assert_eq!(&fs::read(out.join("f.bin")).unwrap()[..data.len()], &data[..]);
}

#[test]
fn fsck_fix_can_be_tried_out_in_a_changes_file_first() {
    let dir = TempDir::new().unwrap();
    let (image, _) = leaked_image(&dir);
    let changes = dir.path().join("try.fxdiff");
    let before = fs::read(&image).unwrap();
    let r = exec(&["fsck", s(&image), "--fix", "--auto", "--diff", s(&changes)]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("Clean."), "{}", r.out);
    assert_eq!(fs::read(&image).unwrap(), before, "the image changed");
    // looked at through the changes the folder is there, and without them it isn't
    let seen = exec(&["ls", s(&image), "\\lost_found", "--diff", s(&changes)]);
    assert!(seen.out.contains("FILE000"), "{}{}", seen.out, seen.err);
    assert_ne!(exec(&["ls", s(&image), "\\lost_found"]).code, 0);
}

#[test]
fn fsck_answers_are_only_for_fix_and_only_one_at_a_time() {
    let dir = TempDir::new().unwrap();
    let (image, _) = leaked_image(&dir);
    for flag in ["--yes", "--no", "--auto"] {
        let r = exec(&["fsck", s(&image), flag]);
        assert_eq!(r.code, 2, "{flag}");
        assert!(r.err.contains("goes with --fix"), "{flag}: {}", r.err);
    }
    let r = exec(&["fsck", s(&image), "--fix", "--yes", "--no"]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("use only one of"), "{}", r.err);
}

// ---- the folder of a USB drive ----

const MIB: u64 = 1 << 20;

/// A stick the way a console leaves it: Data0000 and Data0001 that are its own and then the files
/// with the data, 580 MiB together, with a content partition formatted at 512 MiB.
fn usb_stick(dir: &TempDir) -> PathBuf {
    use fx_core::device::Device;
    use fx_core::usb::UsbDataDevice;
    let mount = dir.path().join("stick");
    let folder = mount.join("Xbox360");
    fs::create_dir_all(&folder).unwrap();
    let sizes = [MIB, MIB, 256 * MIB, 256 * MIB, 66 * MIB];
    for (i, length) in sizes.iter().enumerate() {
        fs::File::create(folder.join(format!("Data{i:04}")))
            .unwrap()
            .set_len(*length)
            .unwrap();
    }
    // the total of the files after the first two, at 0x240 of Data0000
    let first = fs::OpenOptions::new()
        .write(true)
        .open(folder.join("Data0000"))
        .unwrap();
    let total: u64 = sizes[2..].iter().sum();
    {
        use std::io::{Seek, SeekFrom, Write};
        let mut first = first;
        first.seek(SeekFrom::Start(0x240)).unwrap();
        first.write_all(&total.to_be_bytes()).unwrap();
    }
    let device: Device = std::sync::Arc::new(UsbDataDevice::open(&mount, true).unwrap());
    let content = 0x2000_0000u64;
    format_inside(&device, content, device.len() - content);
    mount
}

#[test]
fn the_folder_of_a_usb_drive_is_a_target_like_an_image() {
    let dir = TempDir::new().unwrap();
    let stick = usb_stick(&dir);
    for spec in [stick.clone(), stick.join("Xbox360")] {
        let r = exec(&["info", s(&spec)]);
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
        assert!(r.out.contains("USB drive in"), "{}", r.out);
        assert!(r.out.contains("5 files"), "{}", r.out);
        assert!(r.out.contains("Xbox 360 USB drive"), "{}", r.out);
        assert!(r.out.contains("content"), "{}", r.out);
        assert!(r.out.contains("0x20000000"), "{}", r.out);
        assert!(r.out.contains("68 MB"), "{}", r.out);
    }
}

#[test]
fn files_can_be_put_on_a_usb_drive_and_read_back_from_it() {
    let dir = TempDir::new().unwrap();
    let stick = usb_stick(&dir);
    let local = dir.path().join("save.bin");
    let data: Vec<u8> = (0..300_000).map(|i| (i % 253) as u8).collect();
    fs::write(&local, &data).unwrap();
    let before_data = fs::read(stick.join("Xbox360").join("Data0003")).unwrap();

    let r = exec(&["put", s(&stick), "content", s(&local), "\\Saves\\save.bin"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    // x2 is the same partition, and with one partition it needn't be named
    let r = exec(&["ls", s(&stick), "x2", "\\Saves", "-l"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("save.bin"), "{}", r.out);
    let out = dir.path().join("out");
    fs::create_dir(&out).unwrap();
    let r = exec(&["get", s(&stick), "\\Saves\\save.bin", s(&out), "--quiet"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert_eq!(fs::read(out.join("save.bin")).unwrap(), data);
    let r = exec(&["fsck", s(&stick)]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("Clean."), "{}", r.out);

    // and what was written is in the Data files of the stick, which is what the console reads:
    // the start of the content partition, at 512 MiB, is in Data0003
    let after = fs::read(stick.join("Xbox360").join("Data0003")).unwrap();
    assert_ne!(after, before_data, "nothing reached the Data files");
}

#[test]
fn changes_to_a_usb_drive_can_be_tried_out_in_a_changes_file_first() {
    let dir = TempDir::new().unwrap();
    let stick = usb_stick(&dir);
    let changes = dir.path().join("try.fxdiff");
    let local = dir.path().join("f.bin");
    fs::write(&local, vec![7u8; 100_000]).unwrap();
    let before = fs::read(stick.join("Xbox360").join("Data0003")).unwrap();

    let r = exec(&["put", s(&stick), s(&local), "\\f.bin", "--diff", s(&changes)]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("the drive itself isn't touched"), "{}", r.out);
    assert_eq!(fs::read(stick.join("Xbox360").join("Data0003")).unwrap(), before);
    // seen through the changes the file is there, and without them it isn't
    assert!(exec(&["ls", s(&stick), "--diff", s(&changes)]).out.contains("f.bin"));
    assert!(!exec(&["ls", s(&stick)]).out.contains("f.bin"));
}

#[test]
fn a_usb_drive_cant_be_formatted_or_have_a_backup_restored_onto_it() {
    let dir = TempDir::new().unwrap();
    let stick = usb_stick(&dir);
    let before = fs::read(stick.join("Xbox360").join("Data0000")).unwrap();
    for args in [
        vec!["format", s(&stick), "--all"],
        vec!["format", s(&stick), "--whole"],
        vec!["format", s(&stick), "--all", "--dry-run"],
    ] {
        let r = exec(&args);
        assert_eq!(r.code, 1, "{args:?}: {}{}", r.out, r.err);
        assert!(r.err.contains("USB drive can't be formatted"), "{args:?}: {}", r.err);
    }
    let image = volume_image(&dir, "backup.img");
    let r = exec(&["restore", s(&image), s(&stick)]);
    assert_eq!(r.code, 1, "{}{}", r.out, r.err);
    assert!(r.err.contains("restored onto the files of a USB drive"), "{}", r.err);
    assert_eq!(fs::read(stick.join("Xbox360").join("Data0000")).unwrap(), before);
}

#[test]
fn a_folder_that_isnt_a_usb_drive_says_what_is_missing() {
    let dir = TempDir::new().unwrap();
    let r = exec(&["info", s(dir.path())]);
    assert_eq!(r.code, 1);
    assert!(r.err.contains("can't use"), "{}", r.err);
    assert!(r.err.contains("there is no Data0000"), "{}", r.err);
}

#[test]
fn a_usb_drive_with_nothing_where_a_console_puts_it_says_how_to_look_for_it() {
    let dir = TempDir::new().unwrap();
    let stick = usb_stick(&dir);
    // wipe what the console put at 512 MiB and put a volume where it isn't expected
    {
        use fx_core::device::Device;
        use fx_core::usb::UsbDataDevice;
        let device: Device = std::sync::Arc::new(UsbDataDevice::open(&stick, true).unwrap());
        device.write_at(0x2000_0000, &[0u8; 4096]).unwrap();
        format_inside(&device, 0x2200_0000, 20 * MIB);
    }
    let r = exec(&["info", s(&stick)]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("info --find-volumes"), "{}", r.out);
    assert!(!r.out.contains("Xbox 360 USB drive"), "{}", r.out);

    let r = exec(&["info", s(&stick), "--find-volumes"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("0x22000000"), "{}", r.out);
    assert!(r.out.contains("XTAF"), "{}", r.out);
}

// ---- recover ----

/// An image with these files put on it and then some of them deleted by the program, which is
/// what leaves a file to be found. Gives the image and what each file held, by name.
fn image_with_deleted(dir: &TempDir, kept: &[&str], deleted: &[&str]) -> (PathBuf, Vec<(String, Vec<u8>)>) {
    let image = volume_image(dir, "recover.img");
    let mut contents = Vec::new();
    for (i, name) in kept.iter().chain(deleted).enumerate() {
        let local = dir.path().join(format!("local{i}"));
        let size = 20_000 + i * 7_000;
        let data: Vec<u8> = (0..size).map(|n| ((n * (i + 3)) % 251) as u8).collect();
        fs::write(&local, &data).unwrap();
        let r = exec(&["put", s(&image), s(&local), &format!("\\{name}")]);
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
        contents.push((name.to_string(), data));
    }
    for name in deleted {
        let r = exec(&["rm", s(&image), &format!("\\{name}")]);
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    }
    (image, contents)
}

#[test]
fn recover_lists_what_was_deleted_and_says_how_sure_it_is_and_writes_nothing() {
    let dir = TempDir::new().unwrap();
    let (image, _) = image_with_deleted(&dir, &["keep.bin"], &["gone.bin", "also gone.bin"]);
    let before = fs::read(&image).unwrap();
    let r = exec(&["recover", s(&image)]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(
        r.out.contains("2 deleted: 2 intact, 0 scattered, 0 contested, 0 lost"),
        "{}",
        r.out
    );
    assert!(
        r.out.contains("\\gone.bin") && r.out.contains("\\also gone.bin"),
        "{}",
        r.out
    );
    assert!(!r.out.contains("keep.bin"), "{}", r.out);
    assert!(r.out.contains("intact"), "{}", r.out);
    assert_eq!(fs::read(&image).unwrap(), before, "the image changed");
}

#[test]
fn recover_extract_gets_the_files_out_as_they_were_with_a_report() {
    let dir = TempDir::new().unwrap();
    let (image, contents) = image_with_deleted(&dir, &["keep.bin"], &["gone.bin", "also gone.bin"]);
    let before = fs::read(&image).unwrap();
    let out = dir.path().join("recovered");
    let r = exec(&["recover", s(&image), "--extract", s(&out)]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("2 files recovered"), "{}", r.out);
    for (name, data) in contents.iter().filter(|(n, _)| n != "keep.bin") {
        assert_eq!(&fs::read(out.join(name)).unwrap(), data, "{name}");
    }
    assert!(!out.join("keep.bin").exists());
    let report = fs::read_to_string(out.join("recovery-report.txt")).unwrap();
    assert!(report.contains("intact") && report.contains("\\gone.bin"), "{report}");
    assert_eq!(fs::read(&image).unwrap(), before, "the image changed");

    // asking again doesn't write over what is there
    let r = exec(&["recover", s(&image), "--extract", s(&out)]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert_eq!(
        fs::read(out.join("gone (2).bin")).unwrap(),
        contents.iter().find(|(n, _)| n == "gone.bin").unwrap().1
    );
    assert!(out.join("recovery-report (2).txt").exists());
    assert_eq!(
        fs::read(out.join("gone.bin")).unwrap(),
        contents.iter().find(|(n, _)| n == "gone.bin").unwrap().1
    );
}

#[test]
fn recover_can_be_told_to_keep_only_what_has_some_text_in_its_path() {
    let dir = TempDir::new().unwrap();
    let (image, _) = image_with_deleted(&dir, &[], &["alpha.bin", "beta.bin", "ALPHA two.bin"]);
    let r = exec(&["recover", s(&image), "--path", "alpha"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(
        r.out.contains("\\alpha.bin") && r.out.contains("\\ALPHA two.bin"),
        "{}",
        r.out
    );
    assert!(!r.out.contains("beta.bin"), "{}", r.out);
    let out = dir.path().join("only");
    exec(&["recover", s(&image), "--extract", s(&out), "--path", "beta"]);
    assert!(out.join("beta.bin").exists());
    assert!(!out.join("alpha.bin").exists());
}

#[test]
fn recover_says_when_nothing_was_deleted() {
    let dir = TempDir::new().unwrap();
    let (image, _) = image_with_deleted(&dir, &["keep.bin"], &[]);
    let r = exec(&["recover", s(&image)]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("No deleted files were found."), "{}", r.out);
}

#[test]
fn recover_hides_what_is_lost_unless_asked_and_never_extracts_it() {
    use fx_core::device::{Device, FileDevice};
    use fx_core::fatx::FatxVolume;
    let dir = TempDir::new().unwrap();
    let (image, _) = image_with_deleted(&dir, &["keep.bin"], &["gone.bin"]);
    // the deleted file's entry now says it starts where keep.bin does, which is in use
    let device: Device = std::sync::Arc::new(FileDevice::open(&image, true).unwrap());
    let mut volume = FatxVolume::open(device.clone(), true).unwrap();
    let root = volume.root();
    let keep = volume.resolve("keep.bin").unwrap();
    let keep_first = volume.info(keep).first_cluster;
    let root_at = volume.geometry().cluster_offset(volume.info(root).first_cluster);
    drop(volume);
    let mut raw = vec![0u8; 64 * 64];
    device.read_at(root_at, &mut raw).unwrap();
    let slot = (0..64)
        .find(|&i| raw[i * 64] == 0xE5 && &raw[i * 64 + 2..i * 64 + 10] == b"gone.bin")
        .expect("the deleted entry");
    device
        .write_at(root_at + slot as u64 * 64 + 0x2C, &keep_first.to_be_bytes())
        .unwrap();

    let r = exec(&["recover", s(&image)]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(
        r.out.contains("1 deleted: 0 intact, 0 scattered, 0 contested, 1 lost"),
        "{}",
        r.out
    );
    assert!(!r.out.contains("\\gone.bin"), "{}", r.out);
    assert!(
        r.out.contains("1 more can't be recovered, --all lists them"),
        "{}",
        r.out
    );

    let r = exec(&["recover", s(&image), "--all"]);
    assert!(r.out.contains("lost") && r.out.contains("\\gone.bin"), "{}", r.out);
    assert!(r.out.contains("first cluster is in use"), "{}", r.out);

    let out = dir.path().join("none");
    let r = exec(&["recover", s(&image), "--extract", s(&out), "--all"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("0 files recovered"), "{}", r.out);
    assert!(!out.join("gone.bin").exists());
}

#[test]
fn recover_works_on_the_files_of_a_usb_drive_too() {
    let dir = TempDir::new().unwrap();
    let stick = usb_stick(&dir);
    let local = dir.path().join("save.bin");
    let data: Vec<u8> = (0..150_000).map(|i| (i % 241) as u8).collect();
    fs::write(&local, &data).unwrap();
    assert_eq!(exec(&["put", s(&stick), s(&local), "\\Saves\\save.bin"]).code, 0);
    assert_eq!(exec(&["rm", s(&stick), "\\Saves\\save.bin"]).code, 0);

    let out = dir.path().join("recovered");
    let r = exec(&["recover", s(&stick), "--extract", s(&out)]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert_eq!(fs::read(out.join("Saves").join("save.bin")).unwrap(), data);
}

#[test]
fn recover_options_that_need_a_value_say_so() {
    let dir = TempDir::new().unwrap();
    let (image, _) = image_with_deleted(&dir, &["a.bin"], &[]);
    for flag in ["--extract", "--path"] {
        let r = exec(&["recover", s(&image), flag]);
        assert_eq!(r.code, 2, "{flag}: {}{}", r.out, r.err);
        assert!(r.err.contains(&format!("{flag} needs")), "{flag}: {}", r.err);
    }
}
