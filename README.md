# freeXplorer-rs

**English** · [Español](README.es.md)

A rewrite of [freeXplorer](https://github.com/AlvaroEPena/freeXplorer) that isn't stuck on Windows. It reads and writes Xbox 360 hard drives (FATX/XTAF), formats them, backs them up, repairs them, finds deleted files on them and shows them as a normal drive. It comes as a window and as a small command line program, with no installer.

It was written from public documentation of the file system. No code from any other tool is in it.

**Next fork release candidate:** `1.0.0-rc.2`. The latest published tag is `v1.0.0-rc.1`; keep it unchanged. Once this revision is merged and passes CI, pushing `v1.0.0-rc.2` will build the next six platform/architecture bundles.

![freeXplorer-rs in light mode](screenshots/light.png)

![freeXplorer-rs in dark mode](screenshots/dark.png)

## What it does

- **Browse and copy files** on a drive, an image of one, a USB stick a console set up, a memory unit or a devkit drive: list, copy to and from the PC (with a read-back check), make folders, delete, move and rename.
- **Mount** a partition as a drive letter (Windows, with WinFsp) or a folder (Linux with FUSE, macOS with macFUSE), read-only or read/write, so any file manager can use it.
- **Format** a drive the way a console does, or just its Xbox 1 compatibility partition, and make empty images to practise on.
- **Back up and restore** a whole drive to one verified file, including a failing drive: what can't be read is saved as zeros, reported, and the backup is marked incomplete.
- **Try changes out first.** Every write can go to a separate changes file instead of the drive, to look through, apply behind a verified backup, or throw away. The file fits the same drive through another port or adapter, with 512- or 4096-byte sectors.
- **Check and repair** a volume (`fsck`): chains that loop or run into free clusters, wrong sizes, shared clusters, folders that can't be read, and clusters that belong to nothing, which are kept as files in `lost_found` and not thrown away. Every repair is asked about first.
- **Find deleted files** (`recover`) and say how sure it is of each one, and copy out what can be read. It never writes to the drive.
- **Copy files off a damaged volume** with `get`, including past parts that can't be read.

The window has the first six. [The command line](docs/CLI.md) has all of them.

## Documentation

| | |
|---|---|
| [docs/GUI.md](docs/GUI.md) | the window: what every button does, with the command each one corresponds to |
| [docs/CLI.md](docs/CLI.md) | the command line: every command and option explained, recipes, and the files it makes |
| [README.es.md](README.es.md) and `docs/es/` | all of this in Spanish |
| [docs/BUILDING.md](docs/BUILDING.md) | what you need, how to build, install, run without root on Linux, check your build, GitHub Actions and troubleshooting |
| [docs/COMPARISON.md](docs/COMPARISON.md) and [docs/es/COMPARATIVA.md](docs/es/COMPARATIVA.md) | comparison with FATX and the original freeXplorer-rs, in English and Spanish |
| [docs/GITHUB.md](docs/GITHUB.md) and [docs/es/GITHUB.md](docs/es/GITHUB.md) | how to work with the fork, enable Actions, sync upstream and publish releases |
| `man freexplorer-rs`, `man freexplorer-rs-gui` | the same as manual pages ([man/](man/), in Spanish in [man/es/](man/es/)) |
| [docs/es/COMPARATIVA.md](docs/es/COMPARATIVA.md) | a comparison table of FATX (SourceForge), the original freeXplorer-rs and this version, with what is missing from all three (in Spanish) |
| [fuzz/README.md](fuzz/README.md) | the fuzz targets |
| [PHYSICAL_DISK_TEST_PLAN.md](PHYSICAL_DISK_TEST_PLAN.md) and [PHYSICAL_DISK_TEST_PLAN.es.md](PHYSICAL_DISK_TEST_PLAN.es.md) | a cautious order for testing real drives, in English and Spanish |
| [CHANGES_REVIEW.md](CHANGES_REVIEW.md) and [CHANGES_REVIEW.es.md](CHANGES_REVIEW.es.md) | what changed in this review and what remains, in English and Spanish |

## GitHub Actions and releases

The fork includes three workflows: `ci.yml` checks formatting, Clippy and tests on Linux x86_64, and compiles the workspace on Linux ARM64 and Windows x86_64/ARM64; the macOS job checks the core and platform crates. `fuzz.yml` runs four bounded fuzz targets weekly or on demand. `release.yml` builds six downloadable CLI/GUI bundles when a `v*` tag is pushed: Linux x86_64/ARM64, Windows x86_64/ARM64, and macOS Intel/Apple silicon. Each archive has a SHA-256 file. A hyphenated tag such as `v1.0.0-rc.2` is published as a pre-release.

Both Linux bundles use Ubuntu 24.04 (glibc 2.39), so they may not run on distributions with older glibc. macOS builds are not signed or notarized; Windows binaries are not Authenticode-signed. Successful compilation does not prove that mounting or physical-drive operations work on every platform. See [docs/BUILDING.md](docs/BUILDING.md#github-actions) and [docs/GITHUB.md](docs/GITHUB.md).

## Where it is

Still being built. On Windows the window and the command line tool work. Linux works too, tried on Ubuntu under WSL2. macOS hasn't been run at all.

| | Windows | Linux | macOS |
|---|---|---|---|
| Image files (browse, copy, format, back up) | yes | yes | written, not run yet |
| Real drives | yes | yes | written, not run yet |
| Mounting as a folder or drive | yes, with WinFsp | yes, with FUSE | written, not run yet |
| Window | yes | yes | written, not run yet |

On Linux I formatted, wrote to, backed up and restored a virtual disk through its raw block device, mounted it with FUSE, and did the same things from the window. Volumes written there read back and check clean on Windows too. A real Xbox drive was also used under Linux: files were written through the raw device and through a read/write FUSE mount (copy, rename, delete), read back and checked, then removed again. Restoring a backup hasn't been run on Linux yet.

The Install driver button was tried on Ubuntu, where it installed FUSE 3 with apt. The dnf, pacman and zypper commands and the macOS download page are written but haven't been run.

"Written, not run yet" means it compiles for that system and the part that reads macOS `diskutil` output is tested on saved samples, but I haven't been able to run any of it on a Mac yet. Treat it as untested until that changes.

**Tested without real hardware.** The automated tests (more than 500, run on Linux) use image files and simulated drives, including ones that fail reads, lose power half way through a write, and only take 4096-byte-sector accesses. `fsck --fix` is run against thousands of volumes damaged at random, and the readers of what comes from a drive, a changes file or the settings file are fuzzed. None of that replaces trying it on a real drive: [PHYSICAL_DISK_TEST_PLAN.md](PHYSICAL_DISK_TEST_PLAN.md) lists what is still to be tried.

## Heads up

freeXplorer-rs writes to disks. Formatting and restoring a backup erase whatever is on the target, so check the disk number and keep a backup of anything you care about. Reading, mounting and writing files (from the command line and through a read/write mount, including renaming and deleting, on both Windows and Linux) have been tried on a real drive and checked clean afterwards. Backing up, formatting and restoring have only been run on image files and virtual disks so far, and I haven't tried a drive made with it in a console yet.

The program refuses to write to the disk the computer is running from, and to any disk that has drive letters unless you pass `--allow-pc-disk`. Writable file operations and read/write mounts run a filesystem check first and refuse volumes with structural errors; copying files off (`get`, `recover`, `backup`, read-only mounts) still works on them. To put such a volume right there is `fsck --fix`, which asks before every repair. It changes the volume, so try it with `--diff FILE` first or back the drive up, and read what taking a folder out means in the `fsck` part of [docs/CLI.md](docs/CLI.md). This is a guard and a repair tool, not a guarantee against hardware failure: back the disk up before writing to it, and use `--diff FILE` to rehearse changes without writing to the physical drive.

## Quick start

With the window: run `freexplorer-rs-gui`, pick a drive on the left, pick a partition, press **Mount**. It shows up as a drive or a folder, read-only unless you tick *Allow writing when mounting*.

With the command line (`list` shows the disk names; use `sudo` on Linux and macOS and an administrator prompt on Windows for real disks, or work on an image file, which needs no rights):

```
freexplorer-rs list
freexplorer-rs info disk:sdb
freexplorer-rs ls disk:sdb content '\Content' -l
freexplorer-rs get disk:sdb content '\Content\0000000000000000' ~/backup
freexplorer-rs put practice.img content ~/games/MyGame '\Content\0000000000000000\4D5307E6' --verify
freexplorer-rs fsck practice.img content
freexplorer-rs recover practice.img content --extract ~/recovered
freexplorer-rs backup disk:sdb ~/xbox.img --tolerate-read-errors
```

To practise without risking anything: `freexplorer-rs new-image practice.img --size 8G`, then `format practice.img --all`. And to rehearse a write on a real drive, add `--diff try.fxdiff` to the command and see [Trying things out first](docs/CLI.md#trying-things-out-first).

## What you need

- **Windows 10/11 x86_64 or Windows 11 ARM64**, for real drives and mounting. A graphics driver with OpenGL 2 (anything from the last ten years), the [Microsoft Visual C++ Redistributable](https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist) for the matching architecture (most PCs have it; install the x64 or ARM64 package as appropriate if `VCRUNTIME140.dll` is missing), and [WinFsp](https://winfsp.dev) only for mounting (`winget install WinFsp.WinFsp`, or the Install driver button).
- **Administrator rights** to open a real drive. The window asks for them when it starts on Windows. On Linux and macOS start it with sudo, or on Linux give your user access to one drive with a udev rule ([how](docs/BUILDING.md#running-without-root-linux)).
- **Linux:** FUSE 3 (`sudo apt install fuse3`) for mounting; the Install driver button installs it with apt, dnf, pacman or zypper. For the window, OpenGL and the usual desktop libraries, which any desktop has. The Browse buttons use `xdg-desktop-portal`; without one, type the path instead.
- **macOS:** [macFUSE](https://macfuse.github.io), which needs your approval in System Settings and a restart, so the Install driver button can only open its download page.

To build it yourself you need [Rust](https://rustup.rs) 1.95 or newer: see [docs/BUILDING.md](docs/BUILDING.md).

## Sources

- Free60 wiki, [FATX](https://free60.org/System-Software/Systems/FATX/) and [the Xbox 360 hard drive](https://free60.org/Hardware/Console/HDD/), for the file system layout and the partition offsets
- [patatetom/xtaf](https://github.com/patatetom/xtaf), whose example output from a real drive was used to check the size calculations
- [Coding FATX support for 2.6](https://lkml.iu.edu/hypermail/linux/kernel/0709.2/3089.html) on the Linux kernel mailing list, for the general shape of the format
- [WinFsp](https://winfsp.dev) documentation and headers
- The way `recover` guesses the clusters of a deleted file follows what the `fatx` tool does (SourceForge), without using its code

## Not affiliated

freeXplorer-rs has nothing to do with FATXplorer or its author, or with Microsoft. Xbox and Xbox 360 are trademarks of Microsoft.

## License

GPL 3.0, see [LICENSE](LICENSE). It's GPL because the Rust WinFsp bindings it uses are.

Mounting is powered by WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos, https://github.com/winfsp/winfsp, see [THIRD-PARTY.txt](THIRD-PARTY.txt).
