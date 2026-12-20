# Comparison: FATX · original freeXplorer-rs · this version

[English](COMPARISON.md) · [Español](es/COMPARATIVA.md)

Three tools for working with Xbox 360 (FATX/XTAF) drives from a PC, side by side: what each one does, how it does it, what it is missing, and what none of them has.

- **FATX** is Christophe Duverger's SourceForge project, version 1.20 (November 4, 2026).
- **Original freeXplorer-rs** is the GitHub repository `AlvaroEPena/freeXplorer-rs` as published.
- **This version** is the result of this work: phase 4, with everything completed so far (see [CHANGES_REVIEW.md](../CHANGES_REVIEW.md)).

## How to read this, and where the information comes from

| symbol | meaning |
|---|---|
| ✅ | available |
| 🟡 | partly available or has limitations explained below |
| ❌ | not available |
| ❔ | **not documented** or not verified. This does not mean it is absent. |

- **FATX:** I read its `README`, `TODO`, `BUGS`, `ChangeLog` and the manual pages for its six commands (`fatx`, `fusefatx`, `mkfs.fatx`, `fsck.fatx`, `label.fatx`, `unrm.fatx`), and inspected the source and test file lists. **I did not compile or run it.** The FATX column reflects what its manuals claim.
- **Original:** I only have its public `README.md` (a copy saved on November 1, 2026, with 4 commits). Anything not mentioned in that README is marked ❔ because the program may have commands that are not documented.
- **This version:** every ✅ is backed by automated tests or by running the program. **No physical drive was tested in this review**; statements about hardware tests from the author are attributed to the project README.

## One sentence for each project

- **FATX** is a Linux command-line tool: mount with FUSE, format, label, check and repair, and recover deleted files, with strong code-quality work (tests, sanitizers and valgrind). It has no GUI, no backups and no documented Windows or macOS support.
- **Original freeXplorer-rs** is a cross-platform alternative with a GUI: mount, format, back up and restore, check and copy files on Windows and Linux, with no installer.
- **This version** builds on the original and adds the areas where the other two specialize (repair, deleted-file recovery and trying changes before writing them), plus new safeguards, while documenting what is still missing.

## 1. Identity

| | FATX 1.20 | Original freeXplorer-rs | This version |
|---|---|---|---|
| Author / origin | Christophe Duverger (SourceForge) | AlvaroEPena (GitHub) | Based on the original (AlvaroEPena) |
| Language | C++ (C++26, CMake) | Rust | Rust |
| License | GPL-3.0 | GPL-3.0 | GPL-3.0 |
| Interface | command line only (5 programs plus the `fatx` wrapper) | GUI (egui) and command line (`freexplorer-rs`) | GUI and command line |
| Installation | build with CMake; `INSTALL` and manual packages | one executable per program, no installer | same, with a per-OS installation guide |
| Systems | Linux with FUSE 3 (`FindFUSE3.cmake`); Windows and macOS ❔ | Windows and Linux; macOS written but not run | Windows and Linux; macOS written but not run (same as original) |
| Mounting | FUSE | WinFsp (Windows), FUSE (Linux), macFUSE (macOS) | same as original |
| Documentation | `README`, `INSTALL`, 6 manual pages | `README` | `README`, CLI, GUI, build and GitHub guides, comparison, 2 manual pages, physical-drive test plan and change log, in English and Spanish |

## 2. Features by area

### What it can open

| | FATX | Original | This version |
|---|---|---|---|
| Console hard drive | ✅ (`--table hd`, default) | ✅ | ✅ |
| Disk or partition image | ✅ (regular file, `--table file`) | ✅ | ✅ |
| USB drive prepared by the console | ✅ (`--table usb`; fixed in 1.17) | ❔ | ✅ (`Xbox360` folder containing `Data0000...`) |
| Memory unit (MU) | ✅ (`--table mu`) | ❔ | ✅ (recognized; not tested with a real unit) |
| Development-kit drive | ✅ (`--table kit`) | ❔ | ✅ (recognized; not tested with a real one) |
| Force offset and size | ✅ (`--offset`, `--size`) | ❔ | ✅ (`--offset`, `--size`) |
| Partition names | `sc gc se1 se2 xdv x1 x2` | `content compat sysext sysext2` | both naming sets (`sc gc se1 se2 xdv x1 x2` and `content compat sysext sysext2 syscache gamecache dashboard`) |
| Drive with 4096-byte sectors | ❔ | ❔ | ✅ tested with a simulated device (format, copy, backup, try-out changes, CLI `put` and `get`) |

### Files

| | FATX | Original | This version |
|---|---|---|---|
| List | through the mount | ✅ `ls` | ✅ `ls`, with `-l` |
| Copy from drive to PC | through the mount | ✅ `get` | ✅ `get`; skips damaged looping folders; tolerant mode reports unreadable sectors |
| Copy from PC to drive | through the mount | ✅ `put` | ✅ `put`; `--dry-run`, and `--verify` rereads and compares SHA-256 |
| Create folders, delete, move | through the mount | ❔ | ✅ `mkdir`, `rm -r`, `mv` |
| Names longer than 42 characters | ✅ `--cutname` (truncates; names may collide) | ❔ | ✅ `--cutname` (shortens with a code derived from the full name, avoiding collisions) |
| PC symbolic links | ❔ | ❔ | skipped and counted as a failure; never followed |

### Mounting

| | FATX | Original | This version |
|---|---|---|---|
| Read-only | ✅ `-t` | ✅ (default) | ✅ (default) |
| Read/write | ✅ | ✅ `--rw` | ✅ `--rw` |
| Drive letter (Windows) | — | ✅ `--letter` | ✅ `--letter` |
| Mount folder (Linux/macOS) | ✅ | ✅ | ✅ `--folder` (with checks that it can be used) |
| Owner and permissions | ✅ `--uid --gid --mask` | ❔ | ✅ `--uid --gid --mask` |
| FUSE options (`-o`) | ✅ | ❔ | ✅ |
| Background mode | ✅ (detached by default; `-f` disables it) | ❔ | ✅ `--background` with `--log` |
| Unmount after a delay | ❌ | ✅ `--hold` | ✅ `--hold` |
| Try changes without writing to the drive | ✅ `--diff` | ❔ | ✅ `--diff`, plus try-out mode in the GUI |
| **Show deleted files inside the mount** | ✅ `fusefatx -r` | ❌ | ❌ (see the gaps below) |

### Formatting

| | FATX | Original | This version |
|---|---|---|---|
| Create a file system | ✅ `mkfs.fatx` | ✅ `format` | ✅ `format` |
| Choose partitions | ✅ `-p` | ✅ `--partitions` | ✅ `--partitions` |
| Format the whole drive as a console does (all partitions) | 🟡 (per partition) | ✅ `--all` | ✅ `--all` |
| Xbox 1 compatibility partition only | ✅ `-p x1` | ✅ `--partitions compat` | ✅ |
| Cluster size | ✅ `-c` | ❔ | ✅ `--cluster-size` |
| Label | ✅ `-l` | ❔ | ✅ `--label` |
| Limit Content partition size | ❔ | ❔ | ✅ `--content-size` |
| Dry run | ✅ `-t` | ✅ `--dry-run` | ✅ `--dry-run` |
| Prompts / automatic mode | `-a`, `-n`, `-y` | asks for `disk N`; `--confirm` | asks for `disk N` or `yes`; `--confirm`, `--yes` |
| Empty image for practice | ❔ | ✅ `new-image` | ✅ `new-image` |

### Volume label

| | FATX | Original | This version |
|---|---|---|---|
| View and change | ✅ `label.fatx` | ❔ | ✅ `label` (and a GUI button) |

### Backups

| | FATX | Original | This version |
|---|---|---|---|
| Full backup to a file | ❌ | ✅ `backup` | ✅ `backup` |
| Checksum and verification | ❌ | ✅ `.sha256`, checked during restore | ✅ same, and rereads the backup after clearing the system cache |
| Skip empty regions | ❌ | ✅ | ✅ (`--no-sparse` stores them) |
| Restore to another drive | ❌ | ✅ `restore`, `--keep-header` | ✅ same, and checks the destination size |
| Failing drive: continue and report | ❌ | ❔ | ✅ two-pass `--tolerate-read-errors`, unreadable-sector report, incomplete-backup marker and unreadable-data limit |
| Between 512- and 4096-byte devices | ❔ | ❔ | ✅ tested in both directions |

### Check and repair

| | FATX | Original | This version |
|---|---|---|---|
| Check without changing anything | ✅ `fsck.fatx -t` | ✅ `fsck` | ✅ `fsck` |
| Repair | ✅ `fsck.fatx` (fixes what it finds; the manual does not list what) | ❔ (repair is not documented) | ✅ `fsck --fix`, asking about each repair |
| Automatic mode | ✅ `-a` | ❔ | ✅ `--auto` (only non-destructive repairs); `--yes`; `--no` |
| Broken chains, sizes, shared clusters | ✅ (generally) | ❔ | ✅ truncate, correct size, make a private copy, clear |
| Orphaned clusters | 🟡 `unrm.fatx` recovers lost FAT chains (`--nofat` disables it); FATX's `TODO` says `fsck` does not yet scan every block for lost entries | ❔ | ✅ moved to `lost_found` as `FILE000`...; freeing them is a separate option and never automatic |
| Unreadable folder (impossible filename lengths) | ❔ | ❔ | ✅ mark entries as deleted |
| Unrecoverable folder | ❔ | ❔ | ✅ remove it from the tree while preserving its clusters and a note in `lost_found/README.txt` |
| Folder with more than 4096 entries | ❔ | ❔ | ✅ truncate after the 4096 entries the console reads |
| Disable FAT checking | ✅ `-f` | ❔ | ❌ |
| Repair tests with random damage | ❔ | ❔ | ✅ up to 20,000 damaged volumes per test run |

### Recover deleted files

| | FATX | Original | This version |
|---|---|---|---|
| Find deleted files | ✅ `unrm.fatx` | ❌ | ✅ `recover` |
| How clusters are guessed | ✅ from the first cluster, using free clusters until the size is met; date is preferred (`--nodate` disables it) | — | ✅ same approach, and candidates are compared without taking clusters away from each other |
| Confidence level | ❔ (manual does not describe levels) | — | ✅ `intact`, `scattered`, `contested`, `lost` |
| Recover to a PC folder | ✅ `--local` (does not write to the drive) | — | ✅ `--extract`, with a report for each file's confidence |
| **Restore in place inside the volume** | ✅ (default for `unrm`) | — | ❌ (pending) |
| Include leaked cluster chains | ✅ (`--nolost` disables it) | — | ✅ (`--no-leaked-chains` disables it) |
| Never writes to the drive | only with `-l` or `-t` | — | ✅ always |
| Loops on folders that point to themselves | ❔ | — | ✅ fixed (it used to) |

### Try changes before writing them

| | FATX | Original | This version |
|---|---|---|---|
| Separate changes file (`--diff`) | ✅ in all programs (drive is untouched) | ❔ | ✅ in all commands |
| Review proposed changes | ❔ (manual does not describe a review method) | ❔ | ✅ `diff list` (added, changed, removed) |
| Apply to the drive | ❔ | ❔ | ✅ `diff apply`, after a verified full-drive backup; can resume after interruption |
| Discard | ❔ | ❔ | ✅ `diff discard` |
| Works for same drive on another port/adapter (512/4096) | ❔ | ❔ | ✅ |
| Undo applied changes | ❔ | ❔ | ❌ (pending) |

### Safety

| | FATX | Original | This version |
|---|---|---|---|
| Refuses to write to the system drive or a drive with mounted volumes | ❔ | ✅ (`--allow-pc-disk` bypasses it) | ✅ same |
| Requires typing the drive name before erasing | ❔ | ✅ | ✅ |
| Refuses writes to a volume with structural errors | ❔ | ❔ | ✅ (copying data off is still allowed) |
| Exit codes | combined flags (0, 8, 16 and FUSE codes) | ❔ | 0, 1, 2 and 130 |

### Code and test quality

| | FATX | Original | This version |
|---|---|---|---|
| Tests | ✅ unit and integration (`tests/`: context, device, disk map, entries, partition, FUSE...) | ✅ (`cargo test` in README; count ❔) | ✅ 526 (core 323, CLI 96, mount 31, platform 30, GUI 46) |
| Memory and concurrency analysis | ✅ coverage, dead code, sanitizers, memcheck, helgrind, drd | mostly n/a (Rust) | mostly n/a (Rust; no `unsafe` on Linux/macOS is compiler-enforced; 10 explicit Windows FFI `unsafe` expressions remain isolated) |
| Fuzzing | ❔ | ❔ | ✅ `cargo-fuzz`: scanner, volume (including repair), changes reader and preferences; found and fixed a real loop |
| Simulated failing drive / power loss | ❔ | ❔ | ✅ |
| Simulated 4096-byte sectors | ❔ | ❔ | ✅ |
| Tested on physical hardware | ❔ | the author says partly (see README) | the author says partly; **this review did not test hardware** |

## 3. What FATX has that this version still does not

These are explicit gaps; they avoid implying that this version covers everything:

1. **Show deleted files inside the mount** (`fusefatx -r`): deleted files appear in a read-only folder and can be copied with a file manager. Here, `recover` lists and extracts them, but the mount does not show them.
2. **Restore a deleted file in place** inside the volume (`unrm.fatx` without `--local`). Here, deleted files can only be extracted to the PC.
3. **Choose deleted-file recovery behavior from the command line** (`--nodate`: do not prefer dates; `--nofat`: do not recover lost chains). Here there is `--no-leaked-chains`, but no date preference option.
4. **Disable FAT checking** in `fsck` (`-f`), useful when the FAT itself is damaged and the user wants to inspect the rest.
5. **Answer yes or no to every format prompt** (`mkfs -y` and `-n`): this version has `--yes` and typed confirmation, but no `-n` equivalent.
6. **Combined exit codes** using sums (8 operational, 16 usage), which let scripts distinguish causes.
7. **Memory-quality checks** (valgrind, helgrind, drd, sanitizers). Most do not apply to Rust, but this project has 10 explicit Windows FFI `unsafe` expressions, isolated in Windows-specific modules and not checked with sanitizers.

## 4. What this version has that the other two do not document

- **Try-out changes** with review (`diff list`), application after a verified backup with resume support (`diff apply`), and discard (`diff discard`), using drive identity that does not depend on the port or adapter.
- **Rescue-oriented repair:** mark impossible entries, truncate folders with more than 4096 entries, remove an unreadable folder while preserving everything in `lost_found` and leaving a note; with random-damage tests.
- **Deleted-file recovery with confidence levels** and a per-file report, without ever writing to the drive.
- **Backups tolerant of a failing drive**, marked incomplete, and restore refuses to clone an incomplete backup unless explicitly allowed.
- **`get` tolerant of unreadable sectors**, requesting each sector only once.
- **`put --verify`**, which rereads and compares every file using SHA-256 and checks the volume from scratch.
- **All operations tested with 4096-byte sectors** (simulated drive) and between 512- and 4096-byte adapters.
- **Build, GUI and CLI guides** in Spanish and English, plus a physical-drive test plan.
- **Fuzzing** and random-damage tests.

## 5. Features not yet implemented, by project

### FATX: its own `TODO`

| `TODO` item | In original? | In this version? |
|---|---|---|
| Scan every block in `fsck` to find lost entries | ❌ | ❌ (moves orphaned cluster chains to `lost_found`, but does not search the entire disk for detached directory entries) |
| Parallelize startup scanning | ❌ | ❌ (walks are sequential) |
| Transactional operations | ❌ | 🟡 `diff apply` can resume and power-loss tests exist, but normal volume writes have no barriers between data, FAT and directory entries (pending) |
| `defrag.fatx` (defragment) | ❌ | ❌ |
| `resize.fatx` (resize a partition) | ❌ | ❌ |

### This version: remaining work-list items

| item | status |
|---|---|
| Restore deleted files in place, and recovery dialog in the GUI | pending |
| `--json` output for scripts | pending |
| `diff undo` (undo applied changes by copying back only modified blocks) | pending |
| Typed core API (review, apply, discard), so the GUI does not parse CLI text | pending |
| Privilege helper (`polkit`/`pkexec`) for the GUI | pending (group and `udev` rule cover the need) |
| Faster `diff list` (skip files that do not touch changed blocks) | pending (currently reads everything) |
| `ddrescue`-style recovery: resumable map, retries, reverse reading, more passes | partial (two passes, report and limit) |
| Volume write ordering with barriers and 4096-byte blocks | pending |
| Built-in file browser in the GUI, and GUI support for `fsck --fix`, `recover`, `get` and `put` | pending |

### Original: what its README does not mention

Items marked ❔ in the tables are not documented, not known to be absent: `mkdir`, `rm`, `mv`, `label`, `fsck` repair, deleted-file recovery, a changes file, read-error-tolerant backup and write verification.

## 6. What none of the three has, and might be worth adding

These are **my suggestions**, not commitments or decisions already made. They are ordered by expected value relative to effort; none has been started.

| suggestion | what it would do | effort and risk |
|---|---|---|
| **Resize and clone to a larger drive** (FATX's `resize.fatx` TODO, envisioned as “move my drive to a bigger one”) | a common console-drive need: upgrade to a larger disk without losing data | high; very delicate because the FAT and clusters must move. It would build on try-out mode and verified backups |
| **Machine-readable output and a stable API** (`--json` and a typed module) | automate tasks and stop the GUI from parsing CLI text | medium; already on the work list |
| **Show deleted files in the mount** like `fusefatx -r`, and **restore them in place** | browse and recover from any file manager without going through the PC | medium; in-place restore is the risky part |
| **Safe write ordering** (barriers between data, FAT and entries) and an **operation log** | help a power loss leave orphaned clusters rather than damaged folders, and show what happened | high; affects the write core |
| **Lost-entry scanner** (FATX TODO item) | recover names and structure when a folder is lost, without relying on a healthy directory tree | medium-high |
| **Compare two drives or images** and **sync only changed data** | verify that a backup is identical or update a drive without copying everything | medium |
| **Directory hash manifests** (create and verify a SHA-256 list for a drive folder) | detect silent corruption in games and saves over time | low-medium |
| **Recognize content** (game name from Title ID; STFS packages: title, type, size, thumbnail) | show “Halo 3” instead of `4D5307E6`, and select what to copy or delete | medium; requires reading package formats without third-party code |
| **Drive health** (read SMART and warn before operating on a failing drive) | decide to make a tolerant backup before it is too late | low-medium; depends on OS and adapter |
| **System packages and installers** (AUR, `.deb`, Windows installer and signed binaries; this fork already has CI, six-platform release archives and SHA-256 checksums) | avoid requiring users to build it themselves | low, but ongoing |
| **GUI translation** (the window is currently English-only) | reach more users | low-medium |
| **Parallel scanning** (FATX TODO item) | speed up scans of drives with many folders | medium |
| **Defragmentation** (FATX's `defrag.fatx` TODO) | improve reads on heavily used drives | high; limited benefit on modern drives |

## 7. Which tool to use

| if you want to... | use |
|---|---|
| copy games to a drive and verify they arrived | this version (`put --verify`) or the original |
| try a change before writing to a real drive | this version (`--diff`, `diff list`, `diff apply`) |
| get data off a failing drive | this version (`backup --tolerate-read-errors`, `get --tolerate-read-errors`) |
| repair a damaged volume | this version (`fsck --fix`) or FATX (`fsck.fatx`); back up first on a physical drive |
| recover a deleted file | this version (`recover --extract`, with confidence levels) or FATX (`unrm.fatx`, including in-place); to see them in a file manager, use `fusefatx -r` |
| mount on Linux using only the command line | FATX (`fusefatx`) or this version (`mount`) |
| use a Windows GUI | this version or the original |
| format or create an image for practice | any of the three |

Before any operation that modifies a physical drive, make a backup and preferably rehearse with `--diff` or an image. This version was not tested on a physical drive in this review.
