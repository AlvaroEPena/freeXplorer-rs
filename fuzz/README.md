# Fuzzing

**English** · [Español](README.es.md)

These are `cargo-fuzz` targets for the parts of the program that read what somebody else wrote, or
what a damaged drive holds. A bad input there must never panic, hang or run out of memory. Four of
them are what the program trusts least:

| target | what it feeds | what it exercises |
|---|---|---|
| `partition_scan` | a drive whose first bytes, or the places an Xbox 360 drive, a USB drive, a memory unit and a devkit drive keep their headers at, are the input | the scanner that tells what a drive is, and opening each partition it finds |
| `volume_open` | a FATX volume that is the input | opening it, walking and reading what is in it, `check`, looking for deleted files, and `repair` with every answer yes except releasing leaked clusters (it writes, to a copy in memory) |
| `fxdiff_reader` | a changes file that is the input, for a drive that is always the same | opening it read-only and to write, reading through it, and applying it |
| `preferences` | the settings file of the window | the reader itself (the file is included, not copied), and that what it writes it reads back the same |

## Running

`cargo-fuzz` wants a nightly compiler. A stable one does too if it is told it may:

```
cargo install cargo-fuzz
cd fuzz
export RUSTC_BOOTSTRAP=1
cargo fuzz run volume_open -s none corpus/volume_open seeds/volume_open -- -timeout=10 -max_len=600000
```

`-s none` leaves out the sanitizers, which this program has little use for: it is Rust with no
`unsafe` code on Linux and macOS (and on Windows only calls to the Windows API that these targets don't reach), and
what is looked for is panics, overflow (the targets are built with overflow checks), hangs and memory that grows. `corpus/` is where what the fuzzer finds goes (it is not kept), and
`seeds/` is where it starts from. The seeds are made by `cargo run --example make_seeds`: volumes
with folders, deleted files, a leaked chain and unreadable folders, changes files, and settings.
Every input that ever made a target fail stays in `seeds/` as a regression, such as
`seeds/volume_open/regression_folder_loop.bin`.

A file that made a target fail is kept by `cargo fuzz` in `artifacts/<target>/`. Run it again with
`cargo fuzz run <target> artifacts/<target>/<file>`.

## What it has found

- `volume_open`: `find_deleted` never ended on a volume where the entry of a folder points at the
  cluster of a folder that was already looked at. It went into the same folder again and again, each
  time with new nodes. It now looks at a folder once and says so in its notes.
- The same loop, found afterwards by reading the code and not by the fuzzer, was in `get` (it made about 2000 nested
  folders on the PC), `rm -r`, `diff list` and the path-length check of a move. All four are guarded now.

## What it can't reach

A changes file has a SHA-256 for its header and for every record, which a fuzzer can't guess, so
`fxdiff_reader` gets past the header checks only through the seeds and what can be made from them,
and the records after a changed byte are rejected as damaged. What is after those checks is covered
by the tests of `fx-core` instead.
