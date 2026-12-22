# Comparison: FATX · original freeXplorer-rs · this version

[English](COMPARISON.md) · [Español](es/COMPARATIVA.md)

Three tools for working with Xbox 360 (FATX/XTAF) drives from a PC, side by side: what each one does, how it does it, what
it is missing, and what none of them has. Reviewed on December 21, 2026 against the code of all three and against the FATX
page of the free60 wiki.

- **FATX** is Christophe Duverger's SourceForge project, version 1.20 (November 4, 2026).
- **Original freeXplorer-rs** is the GitHub repository `AlvaroEPena/freeXplorer-rs`, version 1.0.0.
- **This version** is this fork, version 1.0.0-rc.2, with everything completed so far (see
  [CHANGES_REVIEW.md](../CHANGES_REVIEW.md)).

## How to read this, and where the information comes from

| symbol | meaning |
|---|---|
| ✅ | available |
| 🟡 | partly available or has limitations explained in the cell |
| ❌ | not available |
| ❔ | **I could not verify it**: neither the manual nor the code settles it. This does not mean it is absent |

- **FATX:** I read its `README`, `TODO`, `BUGS`, `ChangeLog`, the manual pages for its six commands (`fatx`, `fusefatx`,
  `mkfs.fatx`, `fsck.fatx`, `label.fatx`, `unrm.fatx`) **and its source code** (`src/` and `tests/`). **I did not build or
  run it** (it needs C++26, FUSE 3 and Boost), so its column is what its manuals and code show, not something I saw work.
- **Original:** I read its complete source code, built it and ran its 225 tests (all pass) on Linux x86_64 with Rust
  1.100.1. Every ❌ in its column was checked in the code: the command, option or module does not exist.
- **This version:** built with `--locked`; `cargo fmt --check` and `cargo clippy -D warnings` give no warnings; its 528
  tests pass. Every ✅ is backed by automated tests or by reading the code. **No physical drive was tested in this
  review**; statements about hardware testing (README) are quoted as the author's own.
- **free60:** the [FATX](https://free60.org/System-Software/Systems/FATX) page of the wiki. It is a community wiki, not
  an official specification, and it marks several fields with `?` itself. I use it to cross-check the three programs in
  section 6, not as final truth.

## One sentence for each project

- **FATX** is a Linux command-line tool: mount with FUSE, format, label, check and repair, and recover deleted files, with
  strong code-quality work (581 test cases, sanitizers, valgrind). It has no window, no backups, and no documented support
  for Windows or macOS.
- **Original freeXplorer-rs** is the cross-platform alternative with a window: open hard drives and images, copy files,
  mount, format, back up and restore, and check a volume, on Windows and Linux, with no installer. It does not open USB
  sticks, memory units or devkit drives, and its repair is limited to freeing orphaned clusters.
- **This version** builds on the original and adds what each of the other two is good at (repair, deleted-file recovery,
  trying changes before writing them, opening USB sticks and memory units) plus new safeguards, and records what is still
  missing.

## 1. Identity

| | FATX 1.20 | original freeXplorer-rs 1.0.0 | This version 1.0.0-rc.2 |
|---|---|---|---|
| Author / origin | Christophe Duverger (SourceForge) | AlvaroEPena (GitHub) | based on the original (AlvaroEPena) |
| Language | C++ (C++26, CMake 3.30) | Rust | Rust (needs 1.95 or newer) |
| License | GPL-3.0 | GPL-3.0 | GPL-3.0 |
| Interface | command line only (5 programs + `fatx`, which groups them) | window (egui) and command line (`freexplorer-rs`) | window and command line |
| Installation | build with CMake; `INSTALL` and manual pages | one executable per program, no installer | the same; with an installation guide per system, a `udev` rule and a `.desktop` file |
| Systems | Linux with FUSE 3; Windows and macOS not documented | Windows and Linux; macOS written but never run | Windows and Linux; macOS written but never run (same as the original) |
| Mounting | FUSE | WinFsp (Windows), FUSE (Linux), macFUSE (macOS) | same as the original |
| Documentation | `README`, `INSTALL`, 6 manual pages | only `README.md` | `README`, CLI, window and build guides, 2 manual pages, physical-drive test plan, change log, all in Spanish and English |
| Continuous integration | ❔ (the package has coverage and analysis scripts, but no CI configuration) | ❌ (no `.github`) | ✅ 4 workflows: CI, coverage, weekly fuzzing and Release for six targets |

## 2. What each one does, area by area

### What it can open

| | FATX | Original | This version |
|---|---|---|---|
| Console hard drive | ✅ (`--table hd`, the default) | ✅ | ✅ |
| Image of a drive or a partition | ✅ (plain file, `--table file`) | ✅ | ✅ |
| USB stick a console set up | ✅ (`--table usb`; fixed in 1.17) | ❌ | ✅ (the `Xbox360` folder with the `Data0000...` files) |
| Memory unit (MU) | ✅ (`--table mu`) | ❌ | ✅ (recognized; not tried on a real one) |
| Devkit drive | ✅ (`--table kit`) | ❌ | ✅ (recognized; not tried on a real one) |
| Force offset and size | ✅ (`--offset`, `--size`; the size only with `--offset` or on an image) | ❌ (`info` shows the offsets, but they can't be set) | ✅ (`--offset`, `--size`) |
| Partition names | `sc gc se1 se2 xdv x1 x2` | `content compat sysext sysext2` and aliases (`syscache` and `gamecache` are listed, but they aren't FATX) | both sets of names (`sc gc se1 se2 xdv x1 x2` and `content compat sysext sysext2 syscache gamecache dashboard`) |
| Security sector (serial and the sectors the console may use) | ❌ (doesn't read it) | ✅ | ✅ |
| Drive with 4096-byte sectors | ❔ (its code uses a fixed 512-byte block) | 🟡 (its device layer completes single sectors by reading, changing and writing; no tests with a 4096 drive) | ✅ tested with a simulated drive (format, copy, backup, trial changes, CLI `put` and `get`) |

### Files

| | FATX | Original | This version |
|---|---|---|---|
| List | through the mount | ✅ `ls`, with `-l` | ✅ `ls`, with `-l` |
| Copy from the drive to the PC | through the mount | ✅ `get` | ✅ `get`; skips damaged folders that loop; tolerant mode with a report of unreadable sectors |
| Copy from the PC to the drive | through the mount | ✅ `put` | ✅ `put`; `--dry-run`, and `--verify`, which reads back and compares SHA-256 |
| Make a folder, delete, move | through the mount | ✅ `mkdir`, `rm -r`, `mv` | ✅ `mkdir`, `rm -r`, `mv` |
| Names longer than 42 characters | ✅ `--cutname` (truncates; can repeat names) | ❌ | ✅ `--cutname` (shortens with a code from the full name, so they don't repeat) |
| Symbolic links on the PC | ❌ (doesn't implement FUSE's `symlink` operation) | ❔ (the code doesn't treat them apart) | skipped and counted as a failure, never followed |

### Mounting

| | FATX | Original | This version |
|---|---|---|---|
| Read-only | ✅ `-t` | ✅ (default) | ✅ (default) |
| Read and write | ✅ | ✅ `--rw` | ✅ `--rw` |
| Drive letter (Windows) | — | ✅ `--letter` | ✅ `--letter` |
| Mount folder (Linux/macOS) | ✅ | ✅ `--folder` | ✅ `--folder` (with checks that it can be used) |
| All partitions at once | ❌ (one per mount) | ✅ `all` | ✅ `all` |
| Owner and permissions | ✅ `--uid --gid --mask` | ❌ | ✅ `--uid --gid --mask` |
| FUSE options (`-o`) | ✅ | ❌ | ✅ |
| Background | ✅ (detaches by default; `-f` prevents it) | ❌ (stays in the foreground; Enter or Ctrl+C unmounts) | ✅ `--background` with `--log` |
| Unmount only after some time | ❌ | ✅ `--hold` | ✅ `--hold` |
| Try changes without writing to the drive | ✅ `--diff` | ❌ | ✅ `--diff`, and the window has a trial mode |
| **See deleted files inside the mount** | ✅ `fusefatx -r` | ❌ | ❌ (see the gaps, below) |

### Formatting

| | FATX | Original | This version |
|---|---|---|---|
| Create a file system | ✅ `mkfs.fatx` | ✅ `format` | ✅ `format` |
| Choose a partition | ✅ `-p` | ✅ `--partitions` | ✅ `--partitions` |
| Whole drive as a console does (all partitions) | 🟡 (one partition at a time) | ✅ `--all` (and `--whole`) | ✅ `--all` (and `--whole`) |
| Only the Xbox 1 compatibility partition | ✅ `-p x1` | ✅ `--partitions compat` | ✅ |
| Cluster size | ✅ `-c` (in 512-byte sectors; the default on small partitions can be under 4 KiB, see section 6) | ✅ `--cluster-size` | ✅ `--cluster-size` (4 KiB to 64 KiB) |
| Label | ✅ `-l` | ✅ `--label` | ✅ `--label` |
| Limit the size of Content | 🟡 `--size` (only with `--offset` or on an image) | ✅ `--content-size` | ✅ `--content-size` |
| Dry run | ✅ `-t` | ✅ `--dry-run` | ✅ `--dry-run` |
| Questions / automatic | `-a`, `-n`, `-y` | asks you to type `disk N`; `--confirm`, `--yes` | asks you to type `disk N` or `yes`; `--confirm`, `--yes` |
| Empty image to practise on | 🟡 formats an existing plain file (`--table file`); I didn't see a command that creates it | ✅ `new-image` | ✅ `new-image` |

### Volume label

| | FATX | Original | This version |
|---|---|---|---|
| View | ✅ `label.fatx` | ✅ (shown by `info` and the window) | ✅ `label` (and a button in the window) |
| Change after formatting | ✅ `label.fatx -l` | ❌ (only set when formatting with `--label`) | ✅ `label` |

### Backups

| | FATX | Original | This version |
|---|---|---|---|
| Full copy to a file | ❌ | ✅ `backup` | ✅ `backup` |
| Checksum and verification | ❌ | ✅ `.sha256`, checked on restore | ✅ the same, and reads the copy back after dropping the system cache |
| Doesn't store the empty parts | ❌ | ✅ (`--no-sparse` stores them) | ✅ (`--no-sparse` stores them) |
| Restore to another drive | ❌ | ✅ `restore`, `--keep-header`; requires the target not to be smaller | ✅ the same |
| Failing drive: carry on and warn | ❌ | ❌ | ✅ `--tolerate-read-errors` in two passes, report of unreadable sectors, copy marked incomplete, a cap on the unreadable |
| Between 512 and 4096 drives | ❌ | 🟡 (the code handles single sectors; no tests cover it) | ✅ tested both ways |

### Check and repair

| | FATX | Original | This version |
|---|---|---|---|
| Check without changing anything | ✅ `fsck.fatx -t` | ✅ `fsck` | ✅ `fsck` |
| Repair | ✅ `fsck.fatx` (fixes what it finds; the manual doesn't say what) | 🟡 `fsck --fix` only frees orphaned clusters; it reports the rest but doesn't fix it | ✅ `fsck --fix`, asking before every repair |
| Automatic mode | ✅ `-a` (and `-y`, `-n`) | ❌ (`--fix` is all or nothing) | ✅ `--auto` (only what loses nothing); `--yes`; `--no` |
| Broken chains, sizes, shared clusters | ✅ (in general) | ❌ (detects them, doesn't repair) | ✅ cut, set the size, own copy, empty |
| Clusters that belong to nobody | 🟡 `unrm.fatx` recovers lost chains from the FAT (`--nofat` turns it off); FATX's `TODO` says `fsck` doesn't yet scan every block for lost entries | 🟡 frees them (loses them) | ✅ moved to `lost_found` as `FILE000`...; freeing them is a separate option and never automatic |
| Unreadable folder (entries with an impossible name) | ❔ | ❌ (only reports that it can't read it) | ✅ mark the entries as deleted |
| Unreadable folder that can't be saved | ❔ | ❌ | ✅ take it out of the tree, keeping its clusters and a note in `lost_found/README.txt` |
| Folder with more than 4096 entries | ❔ | ❌ | ✅ end it after the 4096 the console reads |
| Turn off the FAT check | ✅ `-f` | ❌ | ❌ |
| Repair tests with random damage | ❔ | ❌ | ✅ up to 20,000 damaged volumes per test |

### Recover deleted files

| | FATX | Original | This version |
|---|---|---|---|
| Look for deleted files | ✅ `unrm.fatx` | ❌ | ✅ `recover` |
| How it guesses the clusters | ✅ from the first one, the free ones until the size is reached; the date decides (`--nodate` turns it off) | — | ✅ the same, and files are compared with each other without taking clusters from either |
| Says how sure it is of each one | ❔ (the manual doesn't mention levels) | — | ✅ `intact`, `scattered`, `contested`, `lost` |
| Recover to a folder on the PC | ✅ `--local` (doesn't write to the drive) | — | ✅ `--extract`, with a report of what each file is worth |
| **Restore in place inside the volume** | ✅ (default in `unrm`) | — | ❌ (pending) |
| Include loose cluster chains | ✅ (`--nolost` turns it off) | — | ✅ (`--no-leaked-chains` turns it off) |
| Never writes to the drive | only with `-l` or `-t` | — | ✅ always |
| Loops on folders that point at themselves | ❔ | — | ✅ fixed (it used to) |

### Trying changes before writing them

| | FATX | Original | This version |
|---|---|---|---|
| Separate changes file (`--diff`) | ✅ in all its programs (the drive isn't touched) | ❌ | ✅ in every command |
| See what would change | ❔ (I found no program that reviews it) | ❌ | ✅ `diff list` (added, changed, removed) |
| Apply it to the drive | ❔ (I found no program that applies it) | ❌ | ✅ `diff apply`, after a verified copy of the whole drive; can be resumed if cut off |
| Discard it | ❔ | ❌ | ✅ `diff discard` |
| Works for the same drive through another port or adapter (512/4096) | ❔ | ❌ | ✅ |
| Undo what was applied | ❔ | ❌ | ❌ (pending) |

### Safety

| | FATX | Original | This version |
|---|---|---|---|
| Refuses to write to the system disk or to disks with mounted volumes | ❔ | ✅ (`--allow-pc-disk` skips it) | ✅ the same |
| You have to type the disk name to erase | ❔ (it asks first; `-y`, `-n` and `-a` answer for you) | ✅ | ✅ |
| Refuses to write to a volume with structural errors | ❔ | ❌ | ✅ (copying data out is still allowed) |
| Exit codes | a sum of conditions (0, 8, 16, and FUSE's) | 0, 1, 2 and 130 | 0, 1, 2 and 130 |

### Code and test quality

| | FATX | Original | This version |
|---|---|---|---|
| Tests | ✅ 581 cases (googletest, 9 files in `tests/`) and integration scripts | ✅ 225 (core 158, CLI 27, platform 22, GUI 14, mount 4) | ✅ 528 (core 324, CLI 97, mount 31, platform 30, GUI 46) |
| Memory and concurrency analysis | ✅ coverage, dead code, sanitizers, memcheck, helgrind, drd | n.a. (Rust) | n.a. (Rust) |
| `unsafe` code | n.a. (C++) | 25 blocks, also on Linux and macOS; no `forbid`/`deny(unsafe_code)` | 10 blocks, all Windows-only and isolated; the compiler forbids it in the rest of the crates (`forbid`/`deny(unsafe_code)`) |
| Fuzzing | ❔ | ❌ | ✅ `cargo-fuzz`: scanner, volume (with repair), changes-file reader and settings reader; found and fixed a real loop |
| Simulated failing drive / power cut | ❔ | ❌ | ✅ |
| Simulated 4096-byte sectors | ❔ | ❌ | ✅ |
| Test coverage measured | ✅ (`generate_coverage.py`) | ❌ | ✅ (`scripts/coverage.sh` and the `coverage.yml` workflow) |
| Tested on real hardware | ❔ | the author claims it, in part (see its README) | the author claims it, in part; **this review tested nothing on hardware** |

## 3. What FATX does and this version doesn't yet

Honest gaps, so nobody assumes this version covers everything:

1. **See deleted files inside the mount** (`fusefatx -r`): deleted files appear in a folder, read-only, and are copied with
   the file explorer. Here `recover` lists and extracts them, but the mount doesn't show them.
2. **Restore a deleted file in place**, inside the volume (`unrm.fatx` without `--local`). Here they are only extracted to
   the PC.
3. **Choose on the command line how recovery works** (`--nodate`: don't prefer by date; `--nofat`: don't recover lost
   chains from the FAT; `--nolost`: don't keep lost chains). Here there is `--no-leaked-chains` but no date control.
4. **Turn off the FAT check** in `fsck` (`-f`), useful when the FAT is what is damaged and you want to see the rest.
5. **Answer `no` to everything at once** (`-n`) when formatting: here there are `--yes` and the typed confirmation, but no
   `-n`.
6. **A summed exit code** (8 operational, 16 usage), which lets a script tell causes apart.
7. **Single thread (`-s`) and FUSE debugging (`-d`)** when mounting.
8. **Memory-quality review** (valgrind, helgrind, drd, sanitizers). In Rust most of it doesn't apply: this version has 10
   `unsafe` blocks, all Windows-only and in isolated modules that haven't gone through sanitizers.

## 4. What this version adds

Checked in the original's code and in FATX's manuals and code. In parentheses, who else has it.

- **Opening USB sticks, memory units and devkit drives** (FATX too; the original doesn't open them).
- **Trying changes** with review (`diff list`), application behind a verified and resumable copy (`diff apply`) and
  discarding (`diff discard`), with a drive identity that doesn't depend on the port or adapter (FATX has `--diff`, but I
  found nothing to review or apply the file; the original has none of this).
- **Repair with rescue**: mark impossible entries, end folders of more than 4096 entries, take an unreadable folder out
  keeping everything it held in `lost_found` and leave a note; with random-damage tests (FATX also repairs, but its manual
  doesn't say what; the original's `fsck --fix` only frees orphaned clusters).
- **Recovering deleted files with confidence levels** and a per-file report, never writing to the drive (FATX recovers,
  without levels; the original doesn't recover).
- **Backups that tolerate a failing drive**, marked incomplete, and a restore that refuses to clone an incomplete copy
  unless you accept it (neither of the other two).
- **`get` that tolerates unreadable sectors**, asking for each sector once (neither of the other two).
- **`put --verify`**, which reads back and compares every file with its SHA-256 and checks the volume from scratch
  (neither of the other two).
- **Refusing to write to a volume with structural errors**, while still letting you copy data out (the original doesn't;
  in FATX I didn't verify).
- **Everything tested with 4096-byte sectors** (simulated drive) and between 512 and 4096 adapters (neither of the other
  two).
- **Background mounting, with owner, permissions and FUSE options** (FATX too; the original doesn't).
- **Changing the label of an already formatted volume** with `label` (FATX too; the original only sets it when
  formatting).
- **A build guide, a window guide and a command-line guide** in Spanish and English, and a physical-drive test plan
  (neither of the other two).
- **Fuzzing, continuous integration and coverage measurement** (neither of the other two; FATX has coverage and analysis
  scripts, but no CI configuration in the package).

## 5. Features not yet implemented, by project

### FATX: its own `TODO`

| `TODO` item | does the original have it? | does this version have it? |
|---|---|---|
| Scan every block in `fsck` to find lost entries | ❌ | ❌ (moves clusters that belong to nobody to `lost_found`, but doesn't look for loose directory entries across the whole drive) |
| Parallelize the startup scan | ❌ | ❌ (the walks are sequential) |
| Operations by transactions | ❌ | 🟡 `diff apply` can be resumed and there are power-cut tests, but the volume's normal write path has no barriers between data, FAT and entries (pending) |
| `defrag.fatx` (defragment) | ❌ | ❌ |
| `resize.fatx` (resize a partition) | ❌ | ❌ |

### This version: what is left of its work list

| item | status |
|---|---|
| Restore deleted files in place, and a recovery dialog in the window | pending |
| `--json` output for scripts | pending |
| `diff undo` (undo what was applied by copying back only what changed) | pending |
| A typed API in the core (review, apply, discard), so nothing has to read the CLI's text | pending |
| A privileged helper (polkit/`pkexec`) for the window | pending (the group and the `udev` rule cover the need) |
| A fast `diff list` (skip files that don't touch changed blocks) | pending (today it reads everything) |
| `ddrescue`-style recovery: a map to resume, retries, reverse reading, more passes | partial (two passes, report, cap) |
| Volume write ordering with barriers, and 4096-byte blocks | pending |
| A built-in explorer in the window, and `fsck --fix`, `recover`, `get`, `put` in the window | pending |

### The original: what it has and what it doesn't

Now checked in its code (before this review only its README was known):

- **Has:** `list`, `info`, `fsck` (with `--fix`, which frees orphaned clusters), `ls`, `get`, `put`, `mkdir`, `rm`, `mv`,
  `format` (with `--label`, `--cluster-size`, `--content-size`), `new-image`, `backup`, `restore` and `mount` (with `--rw`,
  `--letter`, `--folder`, `--hold`, `all`).
- **Doesn't have:** USB sticks, memory units or devkit drives; `--offset` and `--size`; a `label` command; `--uid`,
  `--gid`, `--mask`, `-o` or `--background` when mounting; `--cutname`; the changes file (`--diff`); `recover`; backups or
  `get` that tolerate read errors; repairs beyond freeing clusters; fuzzing or continuous integration.

## 6. On-disk format differences: free60, FATX and this version

What each program writes to the disk is not identical. This table sets three things side by side: what the free60 wiki
says, what FATX 1.20's code does and what this version does. **It is reading code and a wiki: none of the three columns
was checked against a real drive.**

| point | free60 | FATX 1.20 | this version |
|---|---|---|---|
| Month and day of a date | "same format as FAT" (month 1–12, day 1–31) | stores month−1 and day−1 | as FAT |
| Seconds of a time | "bits 4–0 the seconds", in FAT format (in FAT, units of 2 s; the wiki doesn't spell it out) | 0–31 as is, not multiplied | units of 2 s, as FAT |
| Which field is which | `0x34` creation, `0x38` last write, `0x3C` last access | `0x34` creation, **`0x38` access, `0x3C` write** | as free60 |
| Smallest cluster size | the console rejects the volume if the cluster is under 4 KiB (4 KiB to 64 KiB) | its `mkfs` picks clusters of 512 B to 2 KiB on small partitions | the CLI only accepts 4 KiB to 64 KiB; any size is accepted when opening |
| System cache of a memory unit | SFCX | treats it as FATX | treats it as FATX (not tried on a real unit) |
| 16-bit or 32-bit FAT | 16-bit if `L/spc + 1 < 0xFFF0` | 16-bit if `L/spc < 0xFFF0` (no `+1`) | as free60 |
| FAT size and where the data starts | `round_up(max_clusters × entry, 0x1000)` | gives the same result | as free60 |
| Characters allowed in a name | letters, digits and `$ . _` and space observed on real drives | letters, digits, space, `!#$%&'()-.@[]^_{}~` and the backtick | the same set as FATX |
| Limits: 42-character name, 240-character path, 4096 entries per folder, under 4 GiB per file | ✅ | only the 42-character one, as far as I saw | ✅ all four |
| Security sector (`0x2000`): serial, firmware, model and sectors | serial `0x0`, firmware `0x14`, model `0x1C`, sectors `0x58` | doesn't read it | reads serial and sectors; not firmware or model |
| `Data0000` header on a USB stick (ID `0x228`, certificate `0x23C`, size `0x240`, speeds `0x248`/`0x24A`) | ✅ describes all of them | ❔ I didn't check | reads only the size |

What to take from this:

1. **Don't copy FATX's date handling or its `0x38`/`0x3C` field order.** On both points FATX contradicts free60, and this
   version follows free60. FATX on SourceForge may be wrong, or the wiki may be, or the console may do something different
   from both. What settles it is comparing the dates on a USB stick that a real console formatted and filled (`ls -l`
   here against what the console's panel shows).
2. **Cluster size:** this version already avoids the problem; it is one more reason not to copy `mkfs.fatx`'s cluster
   choice on small partitions.
3. **Memory units:** if the system cache is SFCX and not FATX, `format --all` on a memory unit would be writing an `XTAF`
   header where the console expects something else. It needs trying on a real unit, or that partition should be left out
   of formatting.

## 7. What none of the three has, and would be worth having

These are **my proposals**, not commitments or decisions already made. They are ordered by what I think they give for the
effort; none has been started.

| proposal | what it would be for | effort and risk |
|---|---|---|
| **Resize and clone to a bigger drive** (the `resize.fatx` of FATX's `TODO`, seen as "move my drive to a bigger one") | the most requested use of console drives: switching to a bigger one without losing anything | high; the most delicate, the FAT and the clusters have to move. It would lean on the trial mode and the verified copy |
| **Machine-readable output and a stable API** (`--json` and a typed module) | automating, and the window no longer reading the command line's text | medium; it is already on the list |
| **Show deleted files in the mount**, like `fusefatx -r`, and **restore in place** | see and recover from any file explorer, and recover without going through the PC | medium; restoring in place is the risky part |
| **Safe write ordering** (barriers between data, FAT and entries) and an **operations log** | a power cut leaves orphaned clusters, not damaged folders; being able to tell what was done | high; touches the write core |
| **Lost-entry scanner** (the item from FATX's `TODO`) | recover names and structure when a folder was lost, without depending on a healthy tree | medium-high |
| **Compare two drives or images** and **sync only what changed** | check that a copy is identical, or update one drive from another without copying everything | medium |
| **Hash manifests of a tree** (create and verify a SHA-256 list of a folder on the drive) | detect silent corruption of games and saves over time | low-medium |
| **Show more drive details in `info`**: model and firmware (security sector) and, on a USB stick, the device ID, who configured it (console or Microsoft) and the speeds | identify a drive or an image without opening the console; all read-only | low; the offsets are on free60 |
| **Recognize the content** (game name from its Title ID, STFS packages: title, type, size, thumbnail) | people see "Halo 3", not `4D5307E6`; pick what to copy or delete | medium; the package format has to be read, with no third-party code |
| **Drive health** (reading SMART and warning before working on a failing drive) | decide to make the tolerant copy before it's too late | low-medium; depends on the system and the adapter |
| **System packages and installers** (AUR, `.deb`, a Windows installer and signed binaries; this fork already has continuous integration, Release archives for six targets and SHA-256 sums) | no need to build to use it | low, but constant |
| **Interface translation** (the window is English only) | reach more people | low-medium |
| **Parallel scanning** (the item from FATX's `TODO`) | large drives with many folders | medium |
| **Defragmenting** (the `defrag.fatx` of the `TODO`) | better read times on heavily used drives | high; little benefit on modern drives |

## 8. What to use for each thing

| if you want to... | use |
|---|---|
| copy games to a drive and make sure they arrived | this version (`put --verify`) or the original |
| work with a USB stick, a memory unit or a devkit drive | this version or FATX (the original doesn't open them) |
| try a change before writing it to the real drive | this version (`--diff`, `diff list`, `diff apply`) |
| get your data off a failing drive | this version (`backup --tolerate-read-errors`, `get --tolerate-read-errors`) |
| repair a damaged volume | this version (`fsck --fix`) or FATX (`fsck.fatx`); on a real drive, copy first |
| recover a file you deleted | this version (`recover --extract`, with confidence levels) or FATX (`unrm.fatx`, also in place); and if you need to see them in the file explorer, `fusefatx -r` |
| mount on Linux from the command line and nothing more | FATX (`fusefatx`) or this version (`mount`) |
| a window on Windows | this version or the original |
| format or create an image to practise on | any of the three |

Anything that changes a real drive: back up first, and better rehearse it with `--diff` or an image. In this review, this
version was not tested on any real drive.
