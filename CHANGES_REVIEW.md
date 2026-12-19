# Changes in this review

[English](CHANGES_REVIEW.md) · [Español](CHANGES_REVIEW.es.md)

This fork is preparing its first release candidate, **1.0.0-rc.1**. The workspace package versions, release tag and downloadable archives use the same version. This is a pre-release, not a declaration that every platform or physical-drive operation has been fully validated.

This copy includes fixes and improvements to the source code. It does **not** certify the program for every physical drive: no Xbox 360 drive was tested as part of this review. The project records successful runs of `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` on Linux with Rust 1.100. The declared minimum Rust version is 1.95 because egui 0.37 requires it.

## Release packaging update

The release workflow now also builds native Linux ARM64 (`aarch64-unknown-linux-gnu`) and Windows ARM64 (`aarch64-pc-windows-msvc`) packages on GitHub-hosted ARM64 runners. Linux x86_64 and ARM64 both use Ubuntu 24.04, keeping the glibc baseline consistent across Linux architectures. CI also checks the Linux ARM64 and Windows ARM64 workspace builds on pushes and pull requests. These are compile checks only; runtime behavior on physical ARM64 machines and driver combinations still needs validation.

## Work-list status

| item | status |
|---|---|
| Deleted-file recovery: read-only core (`undelete.rs`), with four confidence levels | done |
| Deleted-file recovery: list and extract (`recover`, `--extract`) | done; the CLI calls it `recover` and has no `--list` option (listing is the default) |
| Restore deleted files in place, with a dialog in the window | pending |
| 1. Sector size in `list`, `info` and the window | done |
| 2. Running without root: documentation, udev rule, `.desktop` file and icon | done |
| 3. 4096-byte-sector tests (`.fxdiff`, backup, restore, `put`, `get`) | done, including the real CLI commands through a test-only hook |
| 4. Remove sector size from `.fxdiff` identity | done; older files still open |
| 5. `--json` output | pending |
| 6. `diff undo` | pending |
| 7. `cargo-fuzz` fuzzing | done (four targets); one real bug was found and fixed |
| 8. Typed `fx-core` API to review, apply and discard changes | pending |
| 9. Privilege helper (`polkit`/`pkexec`) for the window | pending (the group and udev-rule approach covers the underlying need) |
| 10. Full `fsck --fix` repair | done: chains, sizes, shared clusters, orphans moved to `lost_found`, and unreadable folders (mark entries, truncate at 4096, or remove the folder with a note); with random-damage tests |
| 11. Faster `diff list` | pending (currently reads and hashes every file in both versions) |
| 12. `ddrescue`-style recovery | partial: two passes, sector report and unreadable-data limit; resumable map file, configurable retries, reverse reading and more passes are still missing |
| 13. Volume write ordering with barriers and 4096-byte blocks | pending |
| 14. Built-in file browser | pending |

## Fixes

- **`fsck --fix`:** it no longer frees orphaned clusters if the scan finds structural errors. It first discovers all orphaned clusters without writing; repairs are then made only if the complete error count is zero. Error and warning totals no longer depend on the message-display limit.
- **Damaged directories:** directories with more than 4096 entries or entries with impossible name lengths are rejected. If reading fails, any partial nodes created during that attempt are discarded.
- **Read-only attribute:** writes, truncation, deletion and renaming of files marked `READ_ONLY` are blocked in the FATX core and the mount layers.
- **Write overflow:** `offset + length` is checked before modifying a file.
- **Content partition geometry:** an alternate geometry is accepted only if its root directory passes a basic consistency check; if no candidate looks coherent, the partition is not mounted.
- **Physical drives:** before a drive is opened, devices are enumerated again and identity, location, capacity, geometry and available identifiers are compared. Protection against the system disk and mounted volumes is reevaluated using current data. Linux keeps exclusive write access; Windows requests exclusive write access.
- **Backups:** the `.sha256` file is created without overwriting an existing file, and cleanup after a failed backup removes only files created by that operation.
- **Writable mounts:** the CLI, GUI and read/write mounts reject volumes with structural errors detected by the preflight check.

## Stage one: data integrity and try-out mode

- **`FXDIFF02` format:** the changes file stores SHA-256 hashes of the original and replacement contents for every modified 4 KiB block, along with a drive-identity fingerprint. Older `FXDIFF01` files are rejected and must be recreated. See “Changes-file identity” below for what binds a file to a drive.
- **Reviewing changes:** `freexplorer-rs diff list <target> --diff FILE [partition]` compares FATX trees and hashes files to find additions, deletions and modifications. It can be cancelled.
- **Explicit application:** `diff apply <target> FILE BACKUP` requires confirmation, verifies the base, checks the modified view with `fsck`, creates a complete SHA-256-verified backup, checks the original blocks again after the backup, applies the changes and runs `fsck` on the resulting device. Before that final check, it asks the operating system to discard its cache so the check reads the written data. It keeps the `.fxdiff` and the backup. The operation is not atomic, but it can be resumed (see below), and the backup must be kept on a different physical drive.
- **Discarding changes:** `diff discard FILE` asks the user to type `yes`; `--yes` skips that confirmation for automation.
- **Copying files to FATX:** `put --verify` flushes pending volume data, asks the operating system to discard its cache, rereads every copied file and compares its SHA-256 hash with the source. It then reopens the volume from scratch and runs `fsck`, which also detects a damaged FAT or directory. `put --dry-run` does not write and reports conflicts, invalid FATX names, shortened names and case-insensitive name collisions.
- **Tolerant reading:** `backup --tolerate-read-errors` runs in two passes (first data that can be read completely, then damaged areas sector by sector), replaces only unrecoverable ranges with zeros and writes a `.bad-sectors.txt` manifest. It stops and removes its partial output if 64 MiB in a row cannot be read (`--max-unreadable` changes that limit). `get --tolerate-read-errors` does the same for file ranges, groups consecutive unreadable sectors and uses the same limit. The `.sha256` file retains an incomplete-backup marker, so deleting the report does not remove the safeguard. Incomplete backups cannot be restored without `restore --allow-incomplete`.
- **Power-loss tests:** one test records the writes made by a FATX operation and replays every prefix against a clean image, checking that `fsck` finds no structural errors. Another simulates a drive cache that loses, reorders and truncates writes made after the last `flush`, and checks that everything confirmed before it survives and damage is limited to data created afterwards.

## Stage two: usability (the window)

- **Review, apply and discard changes:** the “Try-out changes...” button opens a window with all three actions. They run the same `diff list`, `diff apply` and `diff discard` commands as the CLI, keeping both interfaces consistent. Applying asks for a backup path and, for a physical drive, requires the user to type its name; for an image, it uses a checkbox.
- **External unmount detection:** on each frame, the window checks whether a volume was unmounted with `fusermount3 -u` or `umount`; the row returns to “not mounted” and pending data is saved. This is not possible on Windows because the driver does not report it.
- **Saved mount preferences:** folder, long names, owner, group, mask and try-out mode/file are saved between runs (`settings.json`, alongside dark mode). “Allow writing” is deliberately not saved.
- **Tolerant backup from the window:** a checkbox in the backup window enables it and displays a summary of unreadable areas. Restoring an incomplete backup shows a warning and requires another checkbox.
- **egui 0.37:** `eframe` and `egui_extras` were upgraded from 0.36.2 to 0.37.0. The only code change was `Id::new` to `Id::unique`; they produce the same identifier. This requires Rust 1.95.

## Changes-file identity

A `.fxdiff` no longer depends on how a drive is connected (`/dev/sdX`, disk number, bus, model or USB adapter), or on the path of an image file. It is bound to the exact size and contents at five locations on the drive, always at 4096-byte multiples. The sector size reported by the adapter no longer matters: the same drive accepts the same file when seen with 512- or 4096-byte sectors. Each changed block is checked against its hashes again before it is overwritten. The file stores a note about the drive and its connection; `diff list` and `diff apply` show it as `Made for:` and `Used with:` alongside the current connection. Files made by earlier versions, which also depended on the connection, remain usable while the drive is connected in the same way. Known consequence: an exact clone of a drive would accept the same changes (the block-by-block checks make this safe).

## Interrupted application

If `diff apply` is interrupted, run it again with the same file: it checks every block, skips those that already contain the intended data, writes the rest and rejects any other state. If everything has already been applied, it says so and writes nothing. `diff list` reports how many blocks have already been written. A backup made when resuming represents the drive as it exists at that time; keep the backup from the first attempt too. Once writing starts, the operation cannot be stopped safely.

## Cache-bypassing verification

The rereads performed by `put --verify`, backup verification, restore verification and the `fsck` after `diff apply` happen after asking the operating system to discard its cache (`posix_fadvise` and `BLKFLSBUF` on Linux; macOS raw device `/dev/rdiskN` is uncached). This is not available on Windows or for images on macOS. Results report `read_back_uncached` so the output can warn when a reread may have come from memory.

## Tests added to the code

Tests were added for offset overflow, `READ_ONLY` attribute protection, repairing orphans with uncertain ownership, directory entries outside the allowed range, clusters hidden by invalid entries, `fsck` message limits, checksum-file protection and stale disk metadata detection. Later rounds added tests for identity (same drive on another port, moved or copied image, old file, different drive), interrupted and resumed application, two-pass tolerant backup and its limit, cache-bypassing verification, saved preferences, GUI frames drawn without a display, and the end-to-end changes workflow.

## Sector size and running without root

- **Visible sector size:** `list`, `info` and the window's drive list show how the operating system addresses each drive (`512 B sectors`) and, when available (currently Linux, from `queue/physical_block_size`), the drive's physical storage size (`512 B sectors, 4096 B physical` is a 512e drive). If a drive appears with 4096-byte sectors, which a console does not use, the program warns that this is usually the USB adapter's 4K mode.
- **4096-byte-sector tests:** a simulated device accepts only complete, aligned 4096-byte sectors and counts any unaligned access. It is used to test byte access, formatting and scanning a console drive, file reads, `fsck`, copying and restoring between 512- and 4096-byte devices, a backup ending inside a sector and applying changes. No access was misaligned, and results matched the 512-byte device. This was not tested with a real 4096-byte drive. `put` and `get` were also added (writes whose sizes do not match sectors; full reads, small reads and reads from the middle of a sector; deletion, moving, replacing and reopening the drive from scratch), along with tolerant backup on unreadable 4096-byte sectors and try-out changes created through one adapter and applied through the other. The actual CLI commands are tested separately against the same kind of device (see below).
- **Fuzzing (`fuzz/`):** `cargo-fuzz` has four targets: the partition scanner, volume opening (traversal, reading, `check`, deleted-file search and `repair`), the `.fxdiff` reader and the GUI preferences reader (which also checks that written settings can be read back unchanged). Seeds are generated with `cargo run --example make_seeds`; instructions are in the README. Fuzzing found a real bug: `find_deleted` (`recover`) could loop forever if a folder entry pointed to the cluster of another folder already visited, because it kept revisiting the same folder with new nodes. Each folder is now visited once and the condition is reported in the notes. About 600,000 more executions ran after the fix without another failure. The `.fxdiff` reader barely gets past its header because every record has a SHA-256 hash that a fuzzer cannot guess. To reach the preferences reader, `parse` and `render` in `settings.rs` were changed from private to `pub(crate)`.
- **`fsck --fix` and unreadable folders:** a folder with a valid chain but entries with impossible name lengths, or more than 4096 entries, no longer remains an unrepairable error. The tool offers, in order: (1) mark impossible entries as deleted (safe, and the default), leaving what they referenced in `lost_found` as files; or truncate the folder after the 4096 entries the console reads (unsafe); (2) if that is declined, remove the folder from the tree. This loses its names, but moves its clusters and the clusters of its contents to `lost_found`, with `lost_found/README.txt` explaining which folder it was and which `FILE` contains its entries. The root is never removed. `--auto` and `--yes` never remove folders. Tests cover each case and random damage (chains, sizes, first clusters, impossible names, folders overwritten by other data, folders with no cluster or pointed at another chain), checking that repair finishes, leaves no errors, asks nothing on a second run and preserves files the damage did not touch (`FX_REPAIR_SEEDS=20000` checks many more volumes; all 20,000 passed).
- **`.fxdiff` identity without sector size:** new files are tied to exact size and contents at five 4096-byte-aligned locations, not sector size, so the same drive is no longer rejected through another adapter (512 or 4096). `apply` also no longer compares the destination sector size. Files created by earlier versions still open through either adapter; they are checked using the sector size stored in their header. This was verified against hashes computed by the previous version on the same test drives. The exact size is still required: an adapter that truncates a partial final sector reports a different size.
- **`put`, `get` and the rest of the CLI with 4096-byte sectors:** the actual commands (`put --verify`, `get`, `mkdir`, `mv`, `rm -r`, `label`, `fsck`, `format`, `backup`, `restore`) were tested against a simulated device that accepts only complete 4096-byte sectors, and against a 512-byte device for comparison. For this, `Target::open` recognizes in-memory registered devices only in tests (`#[cfg(test)]`). Results matched the 512-byte device and no access was misaligned, except for a real issue: `get --tolerate-read-errors` reread fixed 512-byte chunks, so a bad 4096-byte sector was requested **nine times** (the large read and eight chunks, each an attempt on the full sector) on a failing drive. Chunks now use the device sector size (`FatxVolume::sector_size()`, new), so the sector is requested twice (the large read and the sector retry). `.bad-sectors.txt` reports a single 4096-byte range at the correct location. Other divisions by 512 in `format`, `diff` and `--offset`/`--size` round byte lengths and do not affect 4096-byte devices.
- **Directory traversal:** all recursive directory walks were reviewed. A directory entry pointing to the cluster of another directory already visited (what `fsck` calls “cluster used by another file or loops back”) can make traversal loop forever, because each pass creates new nodes. `check`, `repair`, `put` from the PC (symbolic links are skipped) and mounts were already protected. Missing protections were found in `find_deleted` (`recover`), which could loop forever; `get`, which could create around 2,000 nested folders on the PC and copy files at every level until the path became too long (potentially filling the test disk while extracting damaged data); `diff list`, which could hash the same files 256 times before failing; and, although the CLI currently cannot reach it because it refuses to write to structurally damaged volumes, `rm -r` (infinite recursion and, worse, freeing a cluster shared by another folder) and the path-length check when moving a folder (`deepest_below`, with unbounded recursion and memory use). Now `recover` visits each folder once and reports it; `get` skips the entry, counts a failure and copies the rest; `diff list` fails immediately with a clear message; `rm -r` checks everything before deleting and refuses without deleting anything; and `deepest_below` stops when the path is already too long. Tests cover each traversal, and the `find_deleted` and `deepest_below` tests would hang or exhaust memory if the protection were removed.
- **Running without root on Linux:** the window and CLI need only permission to access the device file. `packaging/70-freexplorer-rs.rules` is a template, deliberately commented out, for granting a group access to a specific drive. `packaging/freexplorer-rs-gui.desktop` adds the window to the application menu, with the icon already used by the window (`crates/fx-gui/assets/icon.png`, installed as `freexplorer-rs` as shown in the README). The permission-denied message mentions this option. This setup was not tested on every Linux distribution.

## Remaining limitations

- No physical drive was tested in this review. `diff apply`, recovery from bad sectors, backups and restores still need controlled testing with images and then with a disposable physical drive. Cache invalidation was measured on regular files, not on a block device.
- Revalidating a device reduces the risk of using stale device information, but no check based on a name, path or metadata can eliminate all hardware races or identify every USB adapter reliably when it exposes no stable serial number.
- `diff apply` warns that the previous backup should be stored on another physical drive, but it cannot prove that the selected destination belongs to a different physical device in every combination of USB, RAID, volumes and file systems. Check manually. Applying changes is not atomic: after a failure, run it again with the same `.fxdiff` or restore the verified backup.
- A power loss can damage data that was being created but had not yet been confirmed by a `flush` (for example, a new folder whose directory entry reached the disk but whose contents did not). Simulated tests did not show damage to earlier data, but they do not replace real power-loss tests, drive-internal caches or USB adapters.
- Tolerant reading recovers readable content but cannot reconstruct lost sectors, and it does not cover directory or metadata errors. Resulting files and backups are marked incomplete, and unreadable ranges are replaced with zeros. A badly damaged drive can take a very long time; a tool such as `ddrescue` may be more appropriate.
- In the original review, Windows and macOS had only `fx-core` and `fx-platform` compiled. The mount module (WinFsp, macFUSE) and the programs depending on it were not compiled or run there. The GitHub Actions workflows added in this fork now attempt a full-workspace compile on Windows and a core/platform check on macOS; those checks must pass on GitHub before they can be treated as verified. Windows cannot currently bypass the cache or detect an external unmount.
- The window was visually checked only with X11 on a virtual display, in light mode.
- `.fxdiff` still requires exactly the same drive size: an adapter that truncates a partial final sector reports a different size and is rejected. A `.fxdiff` created by this version is not readable by the previous version (the identity format changed), although this version can read files from the previous one.
- `fsck --fix` and `recover` were tested only with images, simulated damage and fuzzing. Removing a folder from the tree loses its names: this is intended for images or copies, not the only copy of the data.
- Fuzzing of the `.fxdiff` reader barely gets past the header because every record has a SHA-256 hash the fuzzer cannot guess. The remaining code is covered by regular tests.
- The window cannot repair (`fsck --fix`), recover deleted files (`recover`) or copy files with commands (`get`, `put`); those operations are CLI-only for now.
- The physical-drive validation sequence is in [PHYSICAL_DISK_TEST_PLAN.md](PHYSICAL_DISK_TEST_PLAN.md), with the [Spanish version](PHYSICAL_DISK_TEST_PLAN.es.md).

## Code checks before building

Rust 1.95 or newer is required (egui 0.37). With Rust installed, run these commands from the workspace root:

```sh
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
FX_REPAIR_SEEDS=20000 cargo test -p fx_core random_damage   # optional: many more randomly damaged volumes
```

Fuzzing (`fuzz/README.md`) and the full build guide (`docs/BUILDING.md`) are documented separately. These software checks are necessary, but they do not replace the hardware tests described above.

## GitHub Actions in this fork

The workflows in `.github/workflows/` automate the checks that can run on hosted machines:

- `ci.yml` runs formatting, Clippy and the full workspace test suite on Linux; it compiles all workspace crates and test targets on Windows; and it checks `fx_core` and `fx_platform` on macOS without claiming to validate macFUSE mounting.
- `fuzz.yml` runs the four existing fuzz targets for a short bounded session every week, and can also be started manually from the **Actions** tab.

A successful CI run proves that the configured checks passed on those runner images. It does **not** certify physical-disk operations, controller compatibility, console recognition or runtime mounting on every supported operating system.
