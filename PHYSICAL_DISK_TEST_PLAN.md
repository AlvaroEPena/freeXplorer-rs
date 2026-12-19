# A cautious procedure for testing real Xbox 360 drives

[English](PHYSICAL_DISK_TEST_PLAN.md) · [Español](PHYSICAL_DISK_TEST_PLAN.es.md)

This document does not certify the program for every drive, USB/SATA adapter or console. Its purpose is to reduce risk while validating a physical device.

## What has and has not been tested

The project README reports that file read/write operations were tested on a real Xbox 360 drive under both Windows and Linux. On Linux, it describes direct access and a read/write FUSE mount. It also says that backup, formatting and restore operations were tested only with images and virtual drives, and that a drive created by the program has not been tested in a console. These are earlier project test reports; they were not repeated as part of this review and do not replace validation with your own drive, adapter and operating system.

For this version, the following checks were also run on Linux using images and simulated devices (never a physical drive):

- The automated test suite (`cargo test --workspace`), including simulated read failures, simulated power losses with lost, reordered and partial writes, an interrupted and resumed `diff apply`, and the review/apply/discard workflow in the window.
- A real launch of the window on a virtual display: mount an image, unmount it externally with `fusermount3 -u`, verify that the row notices, and open the try-out changes window.
- A simulated device that accepts only aligned 4096-byte accesses (`StrictSectors`) and counts misaligned ones: format, files, `fsck`, `put` and `get`, backup, tolerant backup, restore, and try-out changes (`.fxdiff`) created through a 512-byte adapter and applied through a 4096-byte adapter, and vice versa. No access was misaligned.
- `fsck --fix` against randomly damaged volumes (broken chains, sizes, first clusters, impossible name lengths, folders overwritten by other data, folders without a cluster or pointed at another chain): up to 20,000 volumes, checking that repair finishes, leaves no errors, asks nothing on a second run, and preserves files untouched by the damage.
- Fuzzing (`fuzz/`) of the partition scanner, volume opening/reading/checking/deleted-file search/repair, the `.fxdiff` reader and preferences reader: hundreds of thousands of executions, which found and helped fix a loop in `recover` when a folder points to itself.
- Compilation of `fx-core` and `fx-platform` for Windows (`x86_64-pc-windows-msvc`) and macOS (`aarch64-apple-darwin`). The mount module (WinFsp and macFUSE) and programs depending on it were not compiled for those systems during that review.

The checks listed above were not repeated in this review with drives that have genuinely bad sectors or a physical disconnection, nor by running the current revision on Windows or macOS. The Windows use mentioned above is a historical project test report, not a result from the new GitHub Actions job.

## Before connecting or modifying the drive

1. Make a complete backup of the original drive. Store the image and its `.sha256` file on another physical drive, not on the Xbox drive you are about to test. Creating the backup verifies the image by default.
2. Carefully check the device identifier (`disk:N`, for example `disk:sdb` on Linux). It can change after disconnecting and reconnecting a drive. `.fxdiff` files no longer depend on it, but the command you type does.
3. Unmount every Xbox-drive partition in the operating system before opening it for writing. Do not use `--allow-pc-disk` as a routine workaround: it is an exception for drives with mounted volumes, not confirmation that the selected device is correct.
4. Do not work with a drive that disconnects, reports I/O errors or shows signs of physical failure. Preserve a recoverable image first, preferably with specialized tools if the drive is failing (see `backup --tolerate-read-errors` below).

## Recommended validation sequence

1. Run `list` and `info disk:ID`; confirm the model, capacity and identifier. Stop if anything differs from the expected drive. Also check the sector-size line. A console drive normally appears as `512 B sectors` (or `512 B sectors, 4096 B physical` for a 512e drive). If it appears as `4096 B sectors`, the USB adapter is in 4K mode: the program warns and may still read the contents, but try another adapter or mode if the partitions are not recognized, and record the result.
2. Create a complete backup: `backup disk:ID /path/on/another/drive/xbox360.img`. Keep `xbox360.img` and `xbox360.img.sha256` together. On Linux, post-backup verification rereads the file after asking the operating system to discard its cache; the program says so if it cannot do that on your system.
3. Run `fsck disk:ID content` and, where appropriate, check the other FATX partitions too. The first check must be without `--fix`.
4. If `fsck` reports structural errors, do not mount the partition read/write (the program will refuse anyway) and do not run `fsck --fix` on the original drive. Copy recoverable data to another medium with `get` (which works even with structural errors) and work on an image copy. If `get` encounters a folder that loops back on itself (`fsck` reports “loops back”), it skips it and counts a failure rather than copying it repeatedly.
5. Practise write operations with `--diff FILE` first. Review the result with `diff list disk:ID --diff FILE content` (or the window's “Try-out changes...” button), then discard it with `diff discard FILE`. Do not apply that file to the original drive during the first round.
6. Use a disk image to validate `put --verify` and `put --dry-run`. Confirm that dry-run does not modify the image and that hashes match on a small copy. When finished, `put --verify` should say it reread “from the drive” and that the volume was checked again with zero errors. If it says the system could not discard its cache, the reread may have come from memory.
7. To test `diff apply`, use a second disposable image, store the backup on another volume, confirm that it can be opened and verified, apply small changes and run `fsck` before and after. Also check that `--offset` and `--size` are rejected. Do not start with physical hardware.
8. Test resuming on a disposable image with many changes (dozens of files): run `diff apply` and interrupt it while it writes (for example with `kill -9` from another terminal, using a large image to allow time). Run `diff list` with the same `.fxdiff`; it should report how many blocks have already been written. Run `diff apply` again with the same file: it should continue, finish with a clean `fsck` and leave files identical to the originals. A third run should report that nothing remains to apply. If you interrupt during the backup, nothing has yet been written to the image and the partial backup remains; delete it or choose another name before retrying.
9. Test connection changes with an image: create a `.fxdiff`, move or rename the image and run `diff list`. It should work and display `Made for:` and `Used with:`. With a physical drive, do the same by disconnecting it and reconnecting through another port, and check that the `.fxdiff` remains valid even if `/dev/sdX` changes.
10. If you have an adapter with a 4096-byte mode (`list` reports `4096 B sectors`) and a drive you can use for testing, create a `.fxdiff` with the drive connected one way, disconnect it, connect it in the other mode (512 or 4096) and run `diff list` with the same file. It should accept it and show `Made for:` and `Used with:`. Applying it to an image or disposable drive must leave the files identical. Record the adapter and mode you used.
11. Only after passing the previous tests and making an independent backup, try a small reversible operation in a test folder on a spare Xbox drive: copy a file, use `put --verify`, read it back, compare its hash, run `fsck` and delete only that file. Always unmount the partition before disconnecting the drive.
12. Keep a record of the results, operating system, program version, USB/SATA adapter and drive model. A successful test with one adapter does not validate all others.

## Window tests

Use a disposable image, not your drive:

- Mount a partition and, from another terminal, unmount it with `fusermount3 -u FOLDER`. Within one second the row should return to “not mounted” and the log should say it was unmounted externally. This is not detected on Windows because the driver does not report it.
- If you configured the `packaging/` udev rule (see “Running without root (Linux)” in the README), check without `sudo` that `info disk:ID` opens the drive and the window lists it; `list --scan` still needs root. Also check that a drive not matching the rule still returns “permission denied”.
- Change the mount options (folder, long names, owner, group, mask, try-out mode), close and reopen the window: they should still be there, and “Allow writing” should start unchecked.
- With try-out mode enabled and changes made, open “Try-out changes...” and test “Review changes”. Then test “Apply to the drive...” on an image copy and check the backup. “Discard changes...” should delete only the changes file.
- Create a backup with “Keep going past parts of the drive that can't be read” checked on a healthy drive: it should not be marked incomplete. When restoring an incomplete backup, the window should show a red warning and prevent continuing until the checkbox is selected.

## Recovery features and their limits

- `backup --tolerate-read-errors` can recover readable sectors and report unreadable ones, but it replaces damaged ranges with zeros. It runs in two passes: first data that can be read completely, then unreadable areas sector by sector. Keep the `.bad-sectors.txt` file alongside the image. It stops and removes the written output if 64 MiB in a row cannot be read (change this with `--max-unreadable`), which usually means a loose cable or an unresponsive drive. It can take a very long time on a failing drive, and can be cancelled at any time.
- The CLI refuses to restore an incomplete backup unless `--allow-incomplete` is specified. The window accepts one only when the checkbox is explicitly selected.
- `get --tolerate-read-errors` does the same for file ranges, not directory or metadata errors, and has the same `--max-unreadable` limit.
- `diff apply` creates and verifies the backup before writing, but it is not transactional. Power, device cache and physical failures can interrupt application. If this happens, run it again with the same `.fxdiff` to resume, or restore the verified backup. The backup must be stored on another physical drive; the program cannot verify that for you.
- A power failure during a FATX-volume write can damage data that was being created and had not yet been confirmed (for example, a new folder). In simulated tests, everything confirmed beforehand survived, but this does not replace a real power-loss test.
- A `.fxdiff` is tied to the drive's size and contents, not to its connection. This means an exact clone of a drive would accept the same changes. This is safe because each block is checked before it is written, and `diff apply` shows `Made for:` and `Used with:` so you can confirm the intended drive.

## Repair and recovery tests (always use a disposable image)

Do all of the following with `new-image` or a copy of a backup, never with the only copy of your data.

1. **`fsck --fix` on an unreadable folder.** Create an image with a folder and files (`new-image test.img --size 6G`, then `mkdir` and `put`). With a hex editor or script, change the first byte of one file's directory entry inside the folder to `0x90`, an impossible filename length. `fsck test.img content` should report “can't read the directory”. `fsck test.img content --fix --no` should display the question about marking the entry as deleted without changing anything. Then run `fsck ... --fix --diff repair.fxdiff`, answer yes and inspect the proposed changes with `diff list`. Finally apply them to a copy and check that `fsck` is clean, the other files in the folder still read identically (compare hashes), and the data referenced by the entry is in `lost_found` as a `FILEnnn`.
2. **Remove a folder from the tree.** Repeat the damage on the folder itself (write arbitrary bytes over its first cluster, with the first byte set to `0x90`) and answer **no** to the first question (mark the entries), then **yes** to “Take the folder out instead?”. Check that the folder is gone, its files and subfolders are in `lost_found` as `FILEnnn`, and `lost_found/README.txt` identifies the original folder and the `FILE` containing its entries. `--auto` and `--yes` must never remove a folder: check `--fix --yes` against another copy of the same damaged image.
3. **Unreadable root.** Damage a root-directory entry in the same way. `fsck --fix` should offer only to mark entries; it must never offer to remove the root. `--auto` should repair it.
4. **`recover`.** Delete several files of different sizes from an image with `rm`, without writing anything else afterwards. `recover test.img content` should list them as `intact`; `--extract folder` should copy them with a `recovery-report.txt`, and hashes should match the originals. Then write new files and repeat: overwritten data should be classified as `scattered`, `contested` or `lost`. `recover` must never write to the image (compare its `.sha256` before and after).
5. After any repair, run a full `fsck`. If the volume is intended for a console, check that the console recognizes it before relying on it.

## Operations that must remain experimental

Until they have been explicitly tested with disposable physical drives and the results verified in an Xbox 360, avoid:

- Formatting partitions on an original drive.
- Restoring an image onto a physical drive.
- Running `fsck --fix` directly on the only copy of your data, especially accepting “Take the folder out instead?” or “End it after the first 4096?” on a real drive: names of the contents will be lost.
- Assuming that a successful operation guarantees that the console will recognize the drive.

## Code checks before building

Rust 1.95 or newer is required (egui 0.37). In an environment with Rust installed, run these commands from the workspace root:

```sh
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
FX_REPAIR_SEEDS=20000 cargo test -p fx_core random_damage   # optional: many more randomly damaged volumes
```

Fuzzing (`fuzz/README.md`) and the full build guide (`docs/BUILDING.md`) are documented separately. These software checks are necessary, but they do not replace the hardware tests above.
