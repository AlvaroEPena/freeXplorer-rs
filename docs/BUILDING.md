# Building, installing and testing

**English** · [Español](es/COMPILAR.md)

## What you need

You need [Rust](https://rustup.rs) **1.95 or newer** (the window's egui 0.37 asks for it) and a C linker. Nothing
else is needed to build on Linux. Windows and macOS need one more thing each because of mounting.

| | to build | to run |
|---|---|---|
| **Windows 10/11 x86_64; Windows 11 ARM64** | Visual Studio Build Tools (the C++ workload), and [LLVM](https://github.com/llvm/llvm-project/releases) (`winget install LLVM.LLVM`), which the WinFsp bindings use while they build. If the build can't find it, set `LIBCLANG_PATH` to its `bin` folder | the [Visual C++ Redistributable](https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist) 2015-2022 for the matching architecture (x64 or ARM64; most PCs already have it), a graphics driver with OpenGL 2, and [WinFsp](https://winfsp.dev) only for mounting (`winget install WinFsp.WinFsp`, or the *Install driver* button) |
| **Linux** | `build-essential` (or your distribution's C compiler and linker). No FUSE headers are needed | FUSE 3 for mounting (`sudo apt install fuse3`; the *Install driver* button does it with apt, dnf, pacman or zypper). For the window: OpenGL and the usual desktop libraries (`libxkbcommon`, `libgl1`, `libegl1`, and the Wayland or X11 ones, which any desktop already has). The *Browse...* buttons use your desktop's file dialog (`xdg-desktop-portal`): without one they do nothing, and you can type the path instead |
| **macOS** | the Xcode command line tools, [macFUSE](https://macfuse.github.io) and `pkg-config` (`brew install pkgconf`), because the mounting library looks for macFUSE while it builds | macFUSE, which needs your approval in System Settings and a restart |

WinFsp is loaded when you mount and isn't needed to start the program or for anything else.

## Building

```
git clone https://github.com/AlvaroEPena/freeXplorer-rs
cd freeXplorer-rs
cargo build --release
```

That makes two programs in `target/release/`:

- `freexplorer-rs` (`freexplorer-rs.exe`), the [command line program](CLI.md)
- `freexplorer-rs-gui`, the [window](GUI.md)

To build only one: `cargo build --release -p freexplorer-rs` or `cargo build --release -p freexplorer-rs-gui`.
There is no installer: the programs are single files.

## Installing

**Windows:** copy the two `.exe` files wherever you like.

**Linux,** for your own user, with the window in your application menu, its icon, and the manual:

```
install -Dm755 target/release/freexplorer-rs-gui ~/.local/bin/freexplorer-rs-gui
install -Dm755 target/release/freexplorer-rs ~/.local/bin/freexplorer-rs
install -Dm644 packaging/freexplorer-rs-gui.desktop ~/.local/share/applications/freexplorer-rs-gui.desktop
install -Dm644 crates/fx-gui/assets/icon.png ~/.local/share/icons/hicolor/256x256/apps/freexplorer-rs.png
install -Dm644 man/freexplorer-rs.1 ~/.local/share/man/man1/freexplorer-rs.1
install -Dm644 man/freexplorer-rs-gui.1 ~/.local/share/man/man1/freexplorer-rs-gui.1
install -Dm644 man/es/man1/freexplorer-rs.1 ~/.local/share/man/es/man1/freexplorer-rs.1
install -Dm644 man/es/man1/freexplorer-rs-gui.1 ~/.local/share/man/es/man1/freexplorer-rs-gui.1
```

`~/.local/bin` has to be in your `PATH`. Use `/usr/local/bin`, `/usr/share/applications`, `/usr/share/icons/...` and
`/usr/local/share/man/man1` (and `/usr/local/share/man/es/man1`) with `sudo` to install for every user. With
`LANG=es_ES.UTF-8`, `man freexplorer-rs` shows the Spanish page.

### Running without root (Linux)

Opening a real drive needs permission on its device file (`/dev/sdb`), and root has it. You don't have to run the whole
window as root for that: give a group access to the one drive you use, add yourself to it, and start the window or the
command line as yourself. Neither asks for more on Linux. `packaging/70-freexplorer-rs.rules` is a template, with
every rule commented out on purpose. The short version:

```
sudo groupadd --system xbox360
sudo usermod -aG xbox360 "$USER"          # then log out and in
udevadm info --query=property --name=/dev/sdb | grep -E 'ID_SERIAL_SHORT|ID_VENDOR_ID|ID_MODEL_ID'
# put the serial (or the adapter's vendor and model) in a rule in the file, then
sudo install -m 644 packaging/70-freexplorer-rs.rules /etc/udev/rules.d/
sudo udevadm control --reload && sudo udevadm trigger --subsystem-match=block
```

Be careful what you open up: whoever is in that group can read and write every byte of the disk the rule matches, so
match your Xbox drive (its serial number) and not every disk. The program still refuses a disk with file systems
mounted, which it takes for a PC disk. `list --scan` only looks inside disks when it is root, but `info disk:sdb` and
everything else work with the group. Mounting goes through FUSE, which an ordinary user can use (`fusermount3`), with a
mount folder that is yours.

## Checking your build

These three are what has to pass before a change is done, and all three pass on this version (Rust 1.100 on Linux):

```
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The tests are a few hundred. Some are worth knowing about:

- `fx-core` has a simulated drive that only takes 4096-byte-sector accesses (`StrictSectors`) and counts any that aren't
  aligned, and runs formatting, files, `fsck`, `put` and `get`, backups and try-out changes through it. The command line
  has the same kind of drive, handed to the real commands (`put`, `get`, `mkdir`, `mv`, `rm`, `label`, `fsck`, `format`,
  `backup`, `restore`) through a hook that only exists in the tests, so the program that is tested is the one that ships.
- A test damages volumes at random (broken chains, wrong sizes, impossible names, folders written over...) and
  checks that `fsck --fix` ends, leaves no errors, asks nothing the second time and keeps every file the damage didn't
  touch. It looks at 120 volumes by default; `FX_REPAIR_SEEDS=20000 cargo test -p fx_core random_damage` looks at 20000.
- The tests that mount a volume through FUSE count only where FUSE can be used, and skip themselves otherwise.

**Coverage.** Install [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov) (`cargo install cargo-llvm-cov`, plus
`rustup component add llvm-tools-preview`) and run `scripts/coverage.sh`, or `scripts/coverage.sh --html` for a report
to open in a browser.

**`unsafe` boundaries.** Linux and macOS builds contain no explicit `unsafe` in the project, enforced by `#![deny(unsafe_code)]` and `#![forbid(unsafe_code)]` in the CLI. Windows still needs a small FFI boundary for raw device-control requests, power requests, sparse-file IOCTLs, WinFsp version/security-descriptor calls and copying a descriptor into a WinFsp-owned buffer. Higher-level operations such as drive enumeration, volume queries, Registry access, elevation checks, DLL loading and the GUI's UAC relaunch now use safe wrappers from `winsafe` and `winreg`. The remaining `unsafe` is confined to `fx-core/src/sparse.rs`, `fx-platform/src/windows.rs` and the `fx-mount/src/winfsp/` module; each area opts in explicitly, so a new `unsafe` elsewhere fails to compile.

**Fuzzing.** `fuzz/` has `cargo-fuzz` targets for the scanner, the volume reader and repair, the changes-file reader
and the settings reader. See [fuzz/README.md](../fuzz/README.md).

**Other systems.** The source-review record also notes that `fx-core` and `fx-platform` were compiled for
`x86_64-pc-windows-msvc` and `aarch64-apple-darwin` with `cargo check --target`. That historical check did not compile the
mount crate. The fork CI now compiles the full workspace on Windows x86_64 and ARM64; the release workflow attempts full
macOS builds with macFUSE installed. Those are build checks, not runtime tests.

**On real hardware.** The tests use image files and simulated drives.
[PHYSICAL_DISK_TEST_PLAN.md](../PHYSICAL_DISK_TEST_PLAN.md) lists what still has to be tried on a real drive, in a
cautious order.

## GitHub Actions

The repository has three workflows under `.github/workflows/`. On a fork, enable Actions from the **Actions** tab before expecting workflows to run. See [GITHUB.md](GITHUB.md) for the fork workflow and release instructions.

| Workflow | Trigger | Checks or output |
|---|---|---|
| `ci.yml` | Push, pull request or manual run | Linux x86_64 runs `cargo fmt`, Clippy, workspace tests and fuzz-manifest formatting. Linux ARM64 and Windows x86_64/ARM64 compile the full workspace and test targets. macOS checks `fx_core` and `fx_platform`; it does not run the macFUSE mount layer. |
| `fuzz.yml` | Weekly schedule or manual run | Runs four `cargo-fuzz` targets for bounded 60-second sessions. Crash inputs are uploaded as artifacts for 14 days when available. |
| `release.yml` | Push a `v*` tag | Builds six CLI/GUI archives for Linux x86_64/ARM64, Windows x86_64/ARM64, macOS Intel and Apple silicon. Each archive has a SHA-256 checksum and is attached to a GitHub Release. |

The fork's next candidate is `1.0.0-rc.2`; the corresponding tag is `v1.0.0-rc.2`. The `v` belongs to the Git tag, not the Cargo workspace version. The release workflow checks that both versions match and marks tags containing a hyphen as pre-releases. Do not reuse the already published `v1.0.0-rc.1` tag.

Both Linux release builds use Ubuntu 24.04 (glibc 2.39), so they may not run on distributions with older glibc. Windows executables are not Authenticode-signed; macOS binaries are not code-signed or notarized. Windows may require the Visual C++ Redistributable; WinFsp is needed only for mounting. Linux needs FUSE 3 for mounting, and macOS needs compatible macFUSE components. A successful build does not validate runtime mounting, physical-disk writes or console recognition. Follow the [physical-drive test plan](../PHYSICAL_DISK_TEST_PLAN.md).

## If something goes wrong

| what you see | what to do |
|---|---|
| the build can't find libclang (Windows) | install LLVM and set `LIBCLANG_PATH` to its `bin` folder. It isn't needed to run the program |
| `VCRUNTIME140.dll` is missing | install the Visual C++ Redistributable (see the table above) |
| a mount fails with a driver message | install WinFsp / FUSE 3 / macFUSE (the *Install driver* button does it where it can) |
| `fusermount3: command not found`, or `/dev/fuse` isn't allowed | install `fuse3`; the window says when the user isn't allowed to use FUSE at all |
| "the system won't let this program open disk ..." | run as administrator or with `sudo`, or give your user access with the udev rule above |
| *Browse...* does nothing (Linux) | there is no `xdg-desktop-portal`; type the path instead |
| "refusing to open ... read/write: fsck found N structural error(s)" | the volume is damaged: copy your files off (`get`), then use `fsck --fix`, ideally with `--diff` first |

## How the code is laid out

| crate | what it is |
|---|---|
| `crates/fx-core` | the block devices, the FATX volume (`fatx/`: reading, writing, `check`, `repair`, `undelete`), the formatter, the Xbox 360 drive layout and scanner, backups, copying and the try-out changes file (`overlay.rs`). It doesn't know which operating system it's on |
| `crates/fx-platform` | finds and opens the real disks (Windows, Linux, macOS), installs the mounting driver, and ties a drive to a changes file |
| `crates/fx-mount` | connects a volume to WinFsp, or to FUSE on Linux and macOS |
| `crates/fx-cli` | the `freexplorer-rs` command |
| `crates/fx-gui` | the window, made with [egui](https://github.com/emilk/egui) |
| `fuzz/` | the fuzz targets and their seeds (not part of the workspace) |
| `packaging/` | the udev rule template and the `.desktop` file |
| `man/` | the manual pages (English, and Spanish in `man/es/`) |

## Built with

Rust, with a few focused crates: `jiff` for FATX timestamps, `sha2` for checksums, `lru`, `thiserror`, `getrandom` and `ctrlc` for the core and command line tool. The window is built with [egui](https://github.com/emilk/egui) through `eframe`, with `egui_extras` and `rfd` for the table and file dialogs. On Windows, mounting uses WinFsp; safe Windows API and Registry access uses `winsafe` and `winreg`, while `windows-sys` remains at the narrow FFI boundaries. On Linux and macOS, mounting goes through FUSE with [`fuser`](https://crates.io/crates/fuser); `rustix` provides safe system-call wrappers and `plist` handles disk details. On Linux the core also uses `rustix` to ask the system to forget what it remembers of a drive, so that a check after writing reads what reached it. The fuzz targets use `libfuzzer-sys`, which is not part of what is built for use.
