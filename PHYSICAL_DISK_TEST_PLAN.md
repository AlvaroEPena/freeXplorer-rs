# Cautious procedure for testing real Xbox 360 drives

This document does not certify the program for every drive, USB/SATA adapter or console. It is intended to reduce risk while validating a physical drive.

**English** · [Español](PHYSICAL_DISK_TEST_PLAN.es.md)

## What has and has not been tested

The project README says that file reads and writes were tested on a real Xbox 360 disk under Linux, both through direct access and through a read/write FUSE mount. It also says that backup, formatting and restore were tested only with images and virtual disks, and that a disk created by the program has not been tested in a console. These earlier tests do not replace validation with your own drive, adapter and operating system.

In addition, this version was tested on Linux with images and simulated devices (never with a physical disk):

- The automated test suite (`cargo test --workspace`), including simulated read failures, simulated power loss with lost, reordered and partial writes, interrupted and resumed `diff apply`, and the GUI flow for reviewing, applying and discarding changes.
- An actual GUI launch on a virtual display: mount an image, unmount it externally with `fusermount3 -u` and check that the row detects it, then open the try-out changes window.
- A simulated device that accepts only aligned 4096-byte accesses (`StrictSectors`) and counts unaligned ones: formatting, files, `fsck`, `put` and `get`, backup, tolerant backup, restore, and try-out changes (`.fxdiff`) created through a 512-byte adapter and applied through a 4096-byte adapter, and vice versa. No access was misaligned.
- `fsck --fix` on randomly damaged volumes (broken chains, sizes, first clusters, impossible filename lengths, folders overwritten by other data, folders without a cluster or pointed at another chain): up to 20,000 volumes, checking that repair terminates, leaves no errors, prompts for nothing on a second run and preserves files untouched by the damage.
- Fuzzing (`fuzz/`) of the partition scanner, volume opening/reading/checking/deleted-file search/repair, `.fxdiff` reader and preferences reader: hundreds of thousands of executions found a loop in `recover` when folders pointed to themselves, which was then fixed.
- Compilation of `fx-core` and `fx-platform` for Windows (`x86_64-pc-windows-msvc`) and macOS (`aarch64-apple-darwin`). The mount layer (WinFsp and macFUSE) and programs depending on it were not compiled for those systems in that source review.

None of the above was tested with genuinely bad sectors, a physical disconnect, or Windows/macOS at runtime. The fork's GitHub Actions workflows now attempt full release builds for six OS/architecture combinations, but a successful build still does not demonstrate runtime mounting or safe physical-drive behavior.

## Before connecting or modifying the drive

1. Make a complete backup of the original drive. Store the image and its `.sha256` file on another physical disk, not on the Xbox drive being tested. Backup creation verifies the image read by default.
2. Carefully check the device identifier (`disk:N`, for example `disk:sdb` on Linux). It can change after disconnecting and reconnecting a drive. `.fxdiff` files no longer depend on it, but the command you type still does.
3. Unmount every Xbox-drive partition from the operating system before opening it for writing. Do not use `--allow-pc-disk` as a routine workaround: it is an exception for drives with mounted volumes, not confirmation that the selected device is correct.
4. Do not work with a drive that disconnects, reports I/O errors or shows physical-failure symptoms. First preserve a recoverable image, preferably with specialized tools if the drive is failing (see `backup --tolerate-read-errors` below).

## Recommended validation sequence

1. Run `list` and `info disk:ID`; confirm the model, capacity and identifier. Stop if anything does not match the expected drive. Also check the sector-size line. A console drive normally appears as `512 B sectors` (or `512 B sectors, 4096 B physical` for a 512e drive). If it appears as `4096 B sectors`, the USB adapter is in 4K mode: the program warns and may still read the contents, but try another adapter or mode if partitions are not recognized, and record the result.
2. Create a complete backup: `backup disk:ID /path/on/another/disk/xbox360.img`. Keep `xbox360.img` and `xbox360.img.sha256` together. On Linux, the subsequent check rereads the file after asking the system to drop its cache; if the system cannot do this, the program says so.
3. Run `fsck disk:ID content` and, where appropriate, check the other FATX partitions too. The first check must be run without `--fix`.
4. If `fsck` reports structural errors, do not mount the partition read/write (the program will also refuse) and do not run `fsck --fix` on the original drive. Copy recoverable data to another medium with `get` (which still works with structural errors) and work on an image copy. `get` skips a folder that loops back on itself (`fsck` reports “loops back”) and counts it as a failure rather than copying it indefinitely.
5. First practice write operations using `--diff FILE`. Review the result with `diff list disk:ID --diff FILE content` (or the GUI's “Try-out changes...” button) and discard it with `diff discard FILE`. Do not apply that file to the original disk during the first round.
6. To validate `put --verify` and `put --dry-run`, use a disk image. Check that dry-run does not modify the image and that hashes match for a small copy. At the end, `put --verify` should say it reread “from the drive” and that the structure was checked again with 0 errors. If it says the system cannot drop its cache, the reread may have come from memory.
7. To test `diff apply`, use a second disposable image, save the backup on another volume, confirm it can be opened and verified, apply small changes and run `fsck` before and after. Also check that `--offset` and `--size` are rejected. Do not start with physical hardware.
8. Test resumption on a disposable image with many changes (dozens of files): start `diff apply` and interrupt it while writing (for example, with `kill -9` from another terminal, using a large image to leave enough time). Run `diff list` with the same `.fxdiff`; it should report how many blocks have already been written. Run `diff apply` again with the same file: it should resume, finish with a clean `fsck` and leave files identical to the originals. A third run should report that nothing remains to apply. If interrupted during the backup, nothing has yet been written to the image and the partial backup remains; delete it or use another name before retrying.
9. Test connection changes on an image: create an `.fxdiff`, move or rename the image and run `diff list`. It should work and show `Made for:` and `Used with:`. With a physical disk, do the same by disconnecting and reconnecting it through another port; check that `.fxdiff` remains valid even if `/dev/sdX` changes.
10. If you have an adapter with a 4096-byte mode (`list` reports `4096 B sectors`) and a disk you can use for testing, create an `.fxdiff` with `--diff` while connected one way, disconnect it, reconnect in the other mode (512 or 4096) and run `diff list` with the same file. It should accept it and show `Made for:` and `Used with:`. Applying it to an image or disposable disk must leave files identical. Record the adapter and mode used.
11. Only after passing the previous tests and making an independent backup, try a small reversible operation in a test folder on a spare Xbox drive: copy one file, use `put --verify`, read it back, compare the hash, run `fsck` and delete only that file. Always unmount the partition before disconnecting the drive.
12. Keep a record of results, operating system, program version, USB/SATA adapter and drive model. A successful test with one adapter does not validate all the others.

## GUI tests

Use a disposable image, not your physical drive:

- Mount a partition and, from another terminal, unmount it with `fusermount3 -u MOUNTPOINT`. Within a second the row should return to “not mounted” and the log should say it was unmounted externally. This is not detected on Windows because the driver does not report it.
- If you configured the `packaging/` udev rule (see “Running without administrator rights” in the README), check without `sudo` that `info disk:ID` can open the drive and the GUI lists it; `list --scan` still requires root. Also check that a drive not matching the rule still reports “permission denied”.
- Change mount options (folder, long names, owner, group, mask and try-out mode), close the GUI and reopen it. They should persist, and “Allow writing” should start unchecked.
- With try-out mode enabled and some changes made, open “Try-out changes...” and select “Review changes”. Then try “Apply to the drive...” on an image copy and inspect the backup. “Discard changes...” should delete only the changes file.
- Create a backup on a healthy drive with “Keep going past parts of the drive that can't be read” checked: it should not be marked incomplete. When restoring an incomplete backup, the GUI should show a red warning and refuse to continue until the checkbox is selected.

## New recovery features and their limits

- `backup --tolerate-read-errors` can recover readable sectors and report unreadable ones, but replaces damaged ranges with zeros. It uses two passes: first sectors that can be read normally, then unreadable areas sector by sector. It keeps `.bad-sectors.txt` next to the image. It stops and deletes its output if 64 MiB in a row are unreadable (change this with `--max-unreadable`), which usually indicates a loose cable or an unresponsive drive. It can take a very long time on a failing disk and can be cancelled at any time.
- The CLI refuses to restore an incomplete backup unless `--allow-incomplete` is provided. The GUI accepts one only if you explicitly select its checkbox.
- `get --tolerate-read-errors` does the same for file ranges, not directory or metadata errors, and also uses the `--max-unreadable` limit.
- `diff apply` creates and verifies a backup before writing, but it is not transactional. Power loss, device caching and hardware failure can interrupt application. If this happens, rerun it with the same `.fxdiff` to resume, or restore the verified backup. The backup must be on another physical drive; the program cannot verify that for you.
- A power loss on a FATX volume can damage what was being created but had not yet been confirmed (for example, a new folder), not earlier data. In simulated tests, everything previously confirmed survived, but this does not replace a real power-cut test.
- An `.fxdiff` is tied to the disk's size and contents, not to how it is connected. An exact clone of a disk therefore accepts the same changes. This is safe because every block is checked before writing, and `diff apply` shows `Made for:` and `Used with:` so you can see which drive it was intended for.

## Repair and recovery tests (always on a disposable image)

Do all of this with `new-image` or a backup copy, never with the only copy of your data.

1. **`fsck --fix` on an unreadable folder.** Create an image containing a folder with files (`new-image test.img --size 6G`, `mkdir`, `put`). With a hex editor or script, change the first byte of one file entry inside the folder to `0x90`, an impossible name length. `fsck test.img content` should report “can't read the directory”. `fsck test.img content --fix --no` should show the prompt to mark the entry deleted without changing anything. Then run `fsck ... --fix --diff repair.fxdiff`, answer yes and inspect the proposed changes with `diff list`. Finally apply them to a copy and check that `fsck` is clean, the other files in the folder still read identically (compare hashes), and the data referenced by the entry is in `lost_found` as a `FILEnnn`.
2. **Remove a folder from the tree.** Repeat the damage on the folder itself (write arbitrary bytes over its first cluster, with first byte `0x90`). Answer **no** to the first prompt (mark entries) and **yes** to “Take the folder out instead?”. Check that the folder is gone, its files and subfolders are in `lost_found` as `FILEnnn`, and `lost_found/README.txt` records which folder it was and which `FILE` contains its entries. `--auto` and `--yes` must never remove a folder; verify this with `--fix --yes` on another copy of the same damaged image.
3. **Unreadable root.** Damage a root entry in the same way. `fsck --fix` should offer to mark entries only, never remove the root, and `--auto` should repair it.
4. **`recover`.** Use `rm` to delete several files of different sizes from an otherwise untouched image, and do not write anything afterward. `recover test.img content` should list them as `intact`; `--extract folder` should copy them with a `recovery-report.txt`, and their hashes should match the originals. Then write new files and repeat: overwritten files should change to `scattered`, `contested` or `lost`. `recover` must never write to the image (compare the image's `.sha256` before and after).
5. After any repair, run a full `fsck`. If the volume is intended for a console, check that the console recognizes it before trusting it.

## Operations that must remain experimental

Until they have been explicitly tested with disposable physical drives and the results verified in an Xbox 360, avoid:

- Formatting partitions on an original drive.
- Restoring an image to a physical drive.
- Running `fsck --fix` directly on the only copy of your data, especially accepting “Take the folder out instead?” or “End it after the first 4096?” on a real drive: the names inside will be lost.
- Assuming that a successful operation guarantees the console will recognize the drive.

## Code checks before building

Rust 1.95 or newer is required (egui 0.37). In an environment with Rust installed, run these from the workspace root:

```sh
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
FX_REPAIR_SEEDS=20000 cargo test -p fx_core random_damage   # optional: many more randomly damaged volumes
```

Fuzzing (`fuzz/README.md`) and the full build guide (`docs/BUILDING.md`) are documented separately. These software checks are necessary, but they do not replace the hardware tests above.
