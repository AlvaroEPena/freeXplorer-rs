# freeXplorer-rs

**English** · [Español](README.es.md)

A rewrite of [freeXplorer](https://github.com/AlvaroEPena/freeXplorer) that isn't stuck on Windows. It reads and writes Xbox 360 hard drives (FATX/XTAF), formats them, backs them up, repairs them, finds deleted files on them and shows them as a normal drive. It comes as a window and as a small command line program, with no installer.

It was written from public documentation of the file system. No code from any other tool is in it.

**Fork release candidate:** `1.0.0-rc.1` (pre-release). Download the platform bundles from this repository's **Releases** page.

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
| [docs/BUILDING.md](docs/BUILDING.md) | what you need, how to build, install, run without root on Linux, check your build, and what to do when something goes wrong |
| [docs/GITHUB.md](docs/GITHUB.md) | how to publish this as a fork, push changes, enable Actions and keep it synced with the original project |
| `man freexplorer-rs`, `man freexplorer-rs-gui` | the same as manual pages ([man/](man/), in Spanish in [man/es/](man/es/)) |
| [docs/COMPARISON.md](docs/COMPARISON.md) | comparison of FATX, the original freeXplorer-rs and this version |
| [docs/es/COMPARATIVA.md](docs/es/COMPARATIVA.md) | the same comparison in Spanish |
| [fuzz/README.md](fuzz/README.md) | the fuzz targets |
| [PHYSICAL_DISK_TEST_PLAN.md](PHYSICAL_DISK_TEST_PLAN.md) | a cautious order for trying the program on a real drive |
| [PHYSICAL_DISK_TEST_PLAN.es.md](PHYSICAL_DISK_TEST_PLAN.es.md) | the physical-drive test plan in Spanish |
| [CHANGES_REVIEW.md](CHANGES_REVIEW.md) | what changed in this review, and what is still to do |
| [CHANGES_REVIEW.es.md](CHANGES_REVIEW.es.md) | the review notes in Spanish |

## Where it is

Still being built. Earlier project testing reports that the window and command line tool were used on Windows, and that Linux was tried on Ubuntu under WSL2. macOS has not been run. Those Windows results are historical reports, not a fresh runtime test of this review: the new Windows Actions job compiles the workspace but does not launch the GUI or mount a physical drive.

| | Windows | Linux | macOS |
|---|---|---|---|
| Image files (browse, copy, format, back up) | yes | yes | written, not run yet |
| Real drives | yes | yes | written, not run yet |
| Mounting as a folder or drive | yes, with WinFsp | yes, with FUSE | written, not run yet |
| Window | yes | yes | written, not run yet |

On Linux I formatted, wrote to, backed up and restored a virtual disk through its raw block device, mounted it with FUSE, and did the same things from the window. Volumes written there read back and check clean on Windows too. A real Xbox drive was also used under Linux: files were written through the raw device and through a read/write FUSE mount (copy, rename, delete), read back and checked, then removed again. Restoring a backup hasn't been run on Linux yet.

The Install driver button was tried on Ubuntu, where it installed FUSE 3 with apt. The dnf, pacman and zypper commands and the macOS download page are written but haven't been run.

"Written, not run yet" means it compiles for that system and the part that reads macOS `diskutil` output is tested on saved samples, but I haven't been able to run any of it on a Mac yet. Treat it as untested until that changes.


**GitHub Actions.** The repository includes automated Linux formatting, lint and test checks, native ARM64 compile checks for Linux and Windows, macOS compile checks, scheduled fuzzing, and a release workflow. Pushing a version tag such as `v1.0.0-rc.1` builds downloadable CLI and GUI bundles for Linux x86_64 and ARM64, Windows x86_64 and ARM64, and macOS (Intel x86_64 and Apple silicon arm64), then attaches six archives and their SHA-256 checksums to a GitHub Release. Both Linux builds use Ubuntu 24.04 (glibc 2.39); the resulting binaries may not run on distributions with an older glibc. The macOS binaries are not signed or notarized; the Windows binaries are not Authenticode-signed. These builds do not exercise physical drives or prove runtime mounting on every operating system or CPU architecture. See [docs/BUILDING.md](docs/BUILDING.md#github-actions).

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

- **Windows 10 or 11, x64**, or **Windows 11 ARM64** for the native ARM64 build; ARM64 runtime use still needs testing on real hardware. You need a graphics driver with OpenGL 2, the [Microsoft Visual C++ Redistributable](https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist) matching the program architecture (x64 or ARM64; most PCs already have the x64 runtime), and [WinFsp](https://winfsp.dev) only for mounting (`winget install WinFsp.WinFsp`, or the Install driver button). WinFsp supports native ARM64 Windows as well as x64. If the x64 build reports a missing `VCRUNTIME140.dll`, install `winget install Microsoft.VCRedist.2015+.x64`.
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
