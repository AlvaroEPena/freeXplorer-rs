# Command line reference

**English** · [Español](es/CLI.md)

`freexplorer-rs` is the command line program. Everything it does is also in [the window](GUI.md), except the
things marked *command line only* below. `freexplorer-rs help` prints a short version of this page, and
`man freexplorer-rs` has the same in manual form.

- [The basics](#the-basics): targets, partitions, paths, safety, exit status
- [Looking around](#looking-around): `list`, `info`, `ls`, `fsck`, `recover`, `label`
- [Moving files](#moving-files): `get`, `put`, `mkdir`, `rm`, `mv`
- [Formatting](#formatting): `format`, `new-image`
- [Backups](#backups): `backup`, `restore`
- [Trying things out first](#trying-things-out-first): `--diff`, `diff list`, `diff apply`, `diff discard`
- [Mounting](#mounting): `mount`
- [Options for every command](#options-for-every-command)
- [Recipes](#recipes)
- [Files the program makes](#files-the-program-makes)

## The basics

### Targets

Almost every command starts with a *target*, which is one of:

| target | what it is | example |
|---|---|---|
| `disk:N` | a physical disk. On Windows `disk:3`, on Linux `disk:sdb`, on macOS `disk:disk2`. `list` shows them. | `disk:sdb` |
| a file | a raw image of a drive or of one partition, such as the ones `backup` and `new-image` make | `practice.img` |
| a folder | a USB stick a console set up: the folder it is mounted in (or its `Xbox360` folder) | `/run/media/you/STICK`, `E:\` |

Physical disks need an administrator prompt or `sudo` (on Linux a group can be given access to one drive
instead, see [BUILDING.md](BUILDING.md#running-without-root-linux)). Image files need no special rights, so they
are the place to practise.

**USB sticks.** A console doesn't make a USB stick a drive of its own. It keeps what would be a hard drive in
files called `Data0000`, `Data0001` and so on, in a folder called `Xbox360`, and leaves the rest of the stick
alone. Give the folder the stick is mounted in, or the `Xbox360` folder in it, as the target, and the files are
read and written as one drive. `Data0000` says how big the data in the files after the first two is, and the files
have to add up to exactly that, or nothing is opened. A stick can be copied to and from, checked, mounted and tried
out like any other target, but it can't be formatted or have a backup restored onto it, because that would lay it
out like a hard drive and write over the files' start. Format it with the console. A stick that doesn't show its
partitions can be looked at with `info --find-volumes`.

**Memory units and devkit drives** are recognised as well. A memory unit shows `syscache` and `content`
partitions, a devkit drive `dashboard` (`xdv`) and `content`. Where they sit is taken from what `fatx` does, and
none of it has been tried on a real memory unit or devkit drive. They can be browsed, copied to and from, checked
and mounted, but `format` lays a drive out like a retail console hard drive, so don't use it on them.

**Sectors.** A console drive is normally addressed in 512-byte sectors. `list` and `info` say how the system
addresses each disk. `4096 B sectors` is usually a USB adapter's 4K mode, and `512 B sectors, 4096 B physical` is a
512e drive (the usual laptop disk, nothing to worry about). The program works in bytes, so the contents are the same
either way, and the same drive seen through either kind of adapter is the same drive for a changes file too. `put`,
`get` (including `--tolerate-read-errors`), `mkdir`, `mv`, `rm`, `label`, `fsck`, `format`, `backup` and `restore` are
tested through the command line itself against a simulated drive that only takes whole 4096-byte sectors.

### Partitions

A console hard drive has these: `content` (games and saves, the big one), `compat` (Xbox 1 compatibility), `sysext`
and `sysext2`. `syscache` and `gamecache` are listed as well, but on a hard drive they aren't FATX (they are the
console's own cache format), so they can't be browsed. A memory unit shows `syscache` and `content`, a devkit drive
`dashboard` and `content`. The short names of `fatx` work too: `x2` (content), `x1` (compat), `se1`, `se2`, `sc`, `gc` and
`xdv` (dashboard). A single-partition image is called `partition`. Commands that take a partition take it right after the target. It can be left out when the
drive has only one FATX partition to open, and otherwise the command lists the ones to choose from.

### Paths

Paths on the drive use backslashes, starting from the root of the partition: `\Content\0000000000000000`. In a
Linux or macOS shell quote them (`'\Games'`) or double the slash (`\\Games`), or the shell eats them. Names are
case-insensitive (FATX ignores capitals), at most 42 characters, and use only the characters FATX allows.
`--cutname` shortens longer names instead of refusing them, and `put --dry-run` says in advance which names
would be refused.

### Safety

- Everything is **read-only** unless the command changes things. Mounts are read-only unless you pass `--rw`.
- Anything that erases a disk asks you to type its name (`disk 3`), or pass `--confirm "disk 3"` in a script.
- The program refuses to write to the disk the computer is running from, and to any disk with drive letters or
  mounted file systems, unless you pass `--allow-pc-disk`.
- Commands that write to a volume and read/write mounts run a check first and **refuse a volume with structural
  errors**. Use `fsck --fix` (ideally with `--diff`, see below) to put it right first.
- `--diff FILE` makes any command a rehearsal: the drive isn't written to and the changes go in a file you can
  review, apply or throw away.
- Copying data **off** a damaged volume is always allowed: `get`, `ls`, `recover`, `backup` and read-only mounts
  don't refuse.

### Exit status

`0` success, `1` the command could not be done (or finished with something that failed or a warning, such as
`get` skipping a damaged folder or zero-filling unreadable parts), `2` the command was used wrong, `130`
cancelled with Ctrl+C.

## Looking around

### `list [--scan]`

Shows the disks connected to this computer and how each one is addressed (`512 B sectors`, or `512 B sectors, 4096 B
physical` for a 512e drive), with a note when it isn't the 512-byte sectors a console drive normally shows.
`--scan` also looks inside each disk to say which hold an Xbox 360 drive; that only works as root or administrator, and a disk with file systems mounted is shown as `[has file systems mounted]` and isn't opened.

### `info <target> [--usage] [--find-volumes]`

Shows the partitions on a drive or image: name, size, offset, format and, for a disk, how it is addressed.
`--usage` adds how much of each partition is used. `--find-volumes` reads the whole drive and says where every XTAF or FATX
volume is, for a drive that isn't recognised (and the way to look at a USB stick that shows nothing).

### `ls <target> [partition] [path] [-l]`

Lists a folder (the root by default). `-l` adds the attributes, size and date of each entry.

### `fsck <target> [partition] [--fix [--auto | --yes | --no]]`

Checks a partition for damage and says what it found. Without `--fix` it only looks.

With `--fix` it asks about every repair, one at a time, and changes nothing that isn't said yes to:

| it finds | it offers |
|---|---|
| a chain that loops, leaves the volume, or runs into a free or bad cluster | cut the chain after the last cluster that is fine; if none is, make a file an empty one (or remove the entry of a folder) |
| a file whose size is more than its chain holds | set its size to what the chain holds |
| a chain longer than its size needs | release the clusters at the end (`[y/N]`), or make the file as big as the chain |
| clusters shared by two files | give a file its own copy of them, or cut its chain before them, or remove its entry |
| a folder or file whose entry has no cluster | remove the entry, or make it an empty file |
| a folder that can't be read because some entries have a name length nothing can have | **mark those entries as deleted**: the folder reads again, and what they pointed at goes to `lost_found` |
| the same folder, with more than 4096 entries, which is as many as a console reads | end it after the first 4096 (`[y/N]`) |
| an unreadable folder, when the offers above are turned down | **take the folder out** of the tree (`[y/N]`), see below |
| clusters that belong to nothing | move each chain into `lost_found` as a file called `FILE000`, `FILE001`..., or release them (`[y/N]`) |

Each question has an answer that loses nothing, which is the one offered (`[Y/n]`). Anything that could lose
something is `[y/N]`: releasing clusters, ending a folder at 4096 entries, taking a folder out.

- `--auto` answers by itself with the ones that lose nothing and leaves the rest.
- `--yes` answers yes to every question, except that it **never releases clusters that belong to nothing**, and it
  never takes a folder out (that is only offered when you turned down marking the entries).
- `--no` answers no to everything, which is a way to see what would be asked.

**Taking a folder out** loses the names in it and nothing else. The folder's own clusters and everything that was in
it (subfolders too) are moved into `lost_found` as files, and `lost_found\README.txt` says which folder it was, why,
and which `FILE` holds its entries as they were. The note is added to if there already is one from an earlier
repair. The root can't be taken out: only the first two offers apply to it.

Leaked clusters are only looked at once no errors are left, because a folder that can't be read may be hiding the
files that own them. The `lost_found` name has no `+` like the one `fatx` uses, because the console doesn't take it
in a name.

A repair changes the volume. Try it with `--diff FILE` first, or back the drive up.

### `recover <target> [partition] [--extract FOLDER] [--path TEXT] [--only-intact] [--all] [--no-leaked-chains]`

Looks for files and folders that were deleted and says how sure it is of each. **It never writes to the drive.**

Deleting something only changes the first byte of its entry, so its name, size and date are still there, but the
list of clusters it was in is not: the file system frees it. So the clusters are guessed, the way `fatx` does it:
from the first cluster, the free ones are taken one after the other until there are enough for the size. Each file is
guessed on its own, and then the guesses are compared:

- **intact**: its clusters were free and in one run. If it was written that way and nothing wrote over it, it is as it was.
- **scattered**: clusters in use had to be skipped (or a chain of leaked clusters was taken in), so it may have
  been in pieces or be partly written over.
- **contested**: another deleted file's guess has some of the same clusters, and nothing says which of the two it is.
  Unlike `fatx`, a cluster two deleted files want isn't taken from one to give to the other, because that can take it
  from a file that was never touched: both keep their guess, and each says which other file it is up against and which
  is newer.
- **lost**: its first cluster is in use again or there aren't enough free clusters.

`--extract FOLDER` copies what can be read to this computer, with the folders it was in, and a
`recovery-report.txt` that says what each one is worth; a name that is taken is given another. `--path TEXT` keeps
what has the text in its path, `--only-intact` leaves out the rest, `--all` lists what is lost too, and
`--no-leaked-chains` doesn't take in chains of clusters that belong to nothing. There is no way yet to put a file back
where it was. A file whose entry was used again for another file leaves nothing to find, and a guess is only a
guess: look at what is scattered or contested before relying on it. A volume where a folder leads back to one
above it is looked through without going round it.

### `label <target> [partition] [NAME | --clear]`

Shows the volume label, or sets it (15 characters at most) or removes it (`--clear`). The label is what the console
and the file manager show for the partition.

## Moving files

### `get <target> [partition] <path> <dest> [--force] [--quiet] [--tolerate-read-errors [--max-unreadable SIZE]]`

Copies a file or a folder from the drive to this computer. `--force` replaces what is already there (without it, a name that exists is skipped and counted as a failure), `--quiet`
prints less.

`--tolerate-read-errors` is for a failing drive: a part of a file that can't be read is replaced with zeros and
listed in a `.bad-sectors.txt` report next to the copy (sectors that follow each other are one entry), and the
command ends with a warning status. When a read fails it is tried again in pieces as big as one sector of the drive
(512 bytes, or 4096 on a drive that shows 4096-byte sectors), so a bad sector is asked for once and not eight
times, which on a failing drive is the difference between a wait and a much longer one. It stops, keeping what it copied, when `--max-unreadable` (64M unless given) in a
row can't be read, which is nearly always a cable that came out or a drive that stopped answering. This only covers the
contents of files: a folder or the file table that can't be read ends the copy.

A folder whose entry points back at a folder that was already copied (damage that `fsck` reports as a cluster that
"loops back") is skipped and reported, and the command ends with a failure status. It doesn't go round and round.

### `put <target> [partition] <source> <path> [--force] [--quiet] [--verify] [--dry-run]`

Copies a file or folder onto the drive. If `path` is a folder that exists the source goes inside it, otherwise `path`
is the new name.

- `--dry-run` writes nothing and says which names FATX would refuse or shorten, and which folders would clash
  because FATX ignores capital letters.
- `--verify` makes what was written permanent, asks the system to forget what it remembers of the drive (Linux, and
  macOS raw disks; where it can't, it says so and the read back may come from memory), reads each copied file back
  and compares SHA-256 with the source. At the end it opens the volume again from scratch and checks it, so a damaged FAT
  or folder is found too. A mismatch is a failure, and the copied file is not rolled back.

Symbolic links on the PC are not followed: each one is skipped and counted as a failure.

### `mkdir <target> [partition] <path>`, `rm <target> [partition] <path> [-r]`, `mv <target> [partition] <from> <to>`

Make a folder, remove a file or folder (`-r` for a folder with things in it), move or rename. `rm -r` looks at
everything it would delete before deleting any of it, and refuses (deleting nothing) if a folder leads back to one
above it.

## Formatting

### `format <target> (--all | --partitions a,b | --whole) [--label NAME] [--cluster-size 16K] [--content-size 100G] [--dry-run] [--yes] [--confirm "disk 3"]`

**Erases.** Lays a drive out like a console's and makes the file systems.

- `--all` formats every partition of a console layout (the system partitions are made if the drive doesn't have them).
- `--partitions content,compat` formats only those (`--partitions compat` is how to redo just the Xbox 1
  compatibility partition).
- `--whole` makes one volume over the whole image; image files only.
- `--cluster-size` (16K by default), `--content-size` limits the content partition (the rest of the drive stays
  unused), `--label` names it, `--dry-run` shows what would be written and writes nothing.
- It lists what will be erased and asks for confirmation: a disk needs its name typed (`disk 3`) or `--confirm
  "disk 3"`, and an image needs `yes` typed or `--yes`. Without either, nothing is changed.

Not for USB sticks (format those with the console), memory units or devkit drives.

### `new-image <file> --size 8G [--partition] [--label NAME] [--cluster-size 16K]`

Makes an empty image to practise on: a whole drive laid out like a console's (at least 5 GB, though the file only
takes the space of what is written), or with `--partition` a single partition of any size. Takes no options of
the other commands.

## Backups

A backup is a raw copy of every sector, the kind of image `dd` makes, of the whole drive, every partition included,
with a `.sha256` file beside it that is checked before a restore. Empty parts aren't stored where the file system
allows it (`--no-sparse` stores them).

### `backup <target> <file> [--no-verify] [--no-sparse] [--tolerate-read-errors [--max-unreadable SIZE]]`

Unless `--no-verify`, the file is read back after asking the system to forget what it remembers of it, so the check
tests what reached the disk and not memory.

`--tolerate-read-errors` is for an old or failing drive. It works in two passes: first every part that reads fine in
one go, so the healthy majority is safe before the damaged parts are asked for, and then the parts it couldn't read
whole, a sector at a time. What can't be read is replaced with zeros and listed in a `.bad-sectors.txt` report, and the
backup is marked **incomplete**, in the report and in the `.sha256`, so deleting the report doesn't remove the mark.
It gives up and deletes what it wrote when `--max-unreadable` (64M unless given, at least 512 bytes) in a row can't be
read. It can be stopped at any time. A failing drive can take seconds for each bad sector: for damage this big a
dedicated recovery tool such as `ddrescue` does a better job.

### `restore <file> <target> [--keep-header] [--no-verify] [--allow-incomplete] [--confirm "disk 3"] [--yes]`

**Erases the target.** Writes a backup onto a drive to make it an exact clone. The backup is checked against its
`.sha256` first, the target has to be at least as big as the drive the backup came from, and the drive is read back
afterwards unless `--no-verify`. An incomplete backup is refused unless `--allow-incomplete`, because the drive it
makes is missing the data that couldn't be read. `--keep-header` leaves the target's own first 512 KB (its security
sector) as it is, which is only for a drive the console sees at the same size as the original.

## Trying things out first

`--diff FILE` goes on any command that opens a drive or an image (it is the safe way to try `put`, `rm`, `mv`,
`mkdir`, `label`, `fsck --fix` and `mount --rw` on a real drive). The drive is opened read-only and every change goes
in `FILE`, made the first time something is written. Give the same `FILE` to later commands to see the changes, and
leave it out to see the drive as it is.

What the file is tied to: the drive's exact length and what is stored at five places on it, not how it is connected
and not the sector size it is shown with. The same drive on another port, through another USB adapter (512- or
4096-byte sectors) or with another disk number still fits, and so does an image that was moved, renamed or copied.
The file keeps a note of the drive and how it was connected, and `diff list` and `diff apply` show it (`Made for:`,
`Used with:`). A different drive, or this one after it was written to some other way, is refused. Files from the
first versions (`FXDIFF01`) must be recreated.

### `diff list <target> --diff FILE [partition]`

Compares the changes with the drive and lists what was added (`+`), changed (`~`) or removed (`-`). Every file is read
on both sides, which is the only way to be sure of what differs, so a big drive takes a while. It can be stopped and it
writes nothing.

### `diff apply <target> <FILE> <backup> [--confirm "disk 3"] [--yes]`

Asks for confirmation (a real drive needs its name typed or `--confirm`, an image takes `--yes`), makes a **verified
backup of the whole drive** at `<backup>` (keep it on another physical drive), writes the changes, then checks the
drive again. The changes file is kept. Each block is checked immediately before it is written and a drive that
changed since is refused.

Applying is not atomic. If it is interrupted (power cut, failing drive), run `diff apply` again with the same file: it
looks at every block, skips those that already are what the changes make them, writes the rest and refuses anything
unexpected. `diff list` says how many blocks are already written. The backup made when you go on is of the drive as it
is then, so keep the one from the first attempt too; the other safe way out is to restore the first backup. Writing
can't be stopped once it has started, because a half written drive is worse than a finished one. Stopping while the
backup is made is safe.

### `diff discard <FILE> [--yes]`

Deletes a changes file, after asking. It only deletes files that are changes files.

## Mounting

### `mount <target> [partition|all] [--rw] [--letter X: | --folder PATH] [--hold SECONDS] [--uid N] [--gid N] [--mask 022] [-o OPTIONS] [--background [--log FILE]]`

Shows a partition as a drive (Windows) or a folder (Linux, macOS) in your file manager. It needs WinFsp on Windows,
FUSE 3 on Linux and macFUSE on macOS. Read-only unless `--rw`.

| option | meaning |
|---|---|
| `--rw` | allow writing |
| `--letter X:` | Windows: the drive letter. Without it a free letter is taken, counting down from Z |
| `--folder PATH` | Linux and macOS: where to mount. Without it, a folder named after the partition inside `freeXplorer-rs` in your home folder |
| `--hold SECONDS` | unmount by itself after this long. Can't be used with `--background` |
| `--uid N`, `--gid N` | who the files belong to (Linux and macOS). The user running the program by default |
| `--mask 022` | permission bits nobody gets, like a umask (Linux and macOS). `022` shows folders as 755 and files as 644. A mount that can't be written never shows write bits |
| `-o OPTIONS` | FUSE options as `mount -o` takes them, comma separated and repeatable: `allow_other`, `allow_root`, `default_permissions`, `noexec`, `nosuid`, `auto_unmount`... `ro` and `rw` mean the same as leaving out or giving `--rw` |
| `--background` | mount, then carry on in the background with no terminal until the drive is unmounted from outside (`fusermount3 -u FOLDER`, `umount`) or the process gets SIGTERM; what was left unwritten is saved first |
| `--log FILE` | with `--background`, keep what the background copy prints in `FILE` |

Without `--background` the command stays in the foreground until Enter or Ctrl+C, and also ends when the drive is
unmounted from outside. Unmount before you unplug the drive.

## Options for every command

Every command that opens a drive or an image takes these (everything except `format`, `new-image`, `backup` and
`restore`):

- `--diff FILE`: see [Trying things out first](#trying-things-out-first).
- `--offset POS --size N`: the FATX partition starts at byte `POS` (`0x130EB0000`, `4G` or plain bytes) and is `N`
  long (`8G`, `512M`), for dumps and drives that aren't laid out like a console's. There has to be an XTAF or FATX
  signature at `POS`, and the size has to be exact, because it decides where the file table is.
- `--cutname`: shorten names longer than 42 characters instead of refusing them. A long name becomes its start, a `~`,
  six hex digits of a hash of the whole name and its extension, so the same name always gives the same result and
  names that only differ after the cut stay different. The long name keeps working as long as `--cutname` is given.
- `--allow-pc-disk`: allow writing to a disk the program takes for a PC disk. Don't.

## Recipes

**Copy a game onto a drive, and be sure it arrived**

```
sudo freexplorer-rs put disk:sdb content ~/games/MyGame '\Content\0000000000000000\4D5307E6' --dry-run
sudo freexplorer-rs put disk:sdb content ~/games/MyGame '\Content\0000000000000000\4D5307E6' --verify
```

**Rehearse a change on a real drive, look at it, apply it behind a backup**

```
sudo freexplorer-rs put disk:sdb content ~/games/MyGame '\Games' --diff ~/try.fxdiff
sudo freexplorer-rs ls disk:sdb content '\Games' --diff ~/try.fxdiff
sudo freexplorer-rs diff list disk:sdb --diff ~/try.fxdiff content
sudo freexplorer-rs diff apply disk:sdb ~/try.fxdiff /media/other/before.img --confirm "disk sdb"
```

**A drive that is starting to fail: get everything off it**

```
sudo freexplorer-rs backup disk:sdb /media/other/xbox.img --tolerate-read-errors --max-unreadable 16M
freexplorer-rs fsck /media/other/xbox.img content
freexplorer-rs get /media/other/xbox.img content '\Content' ~/rescued --tolerate-read-errors
freexplorer-rs recover /media/other/xbox.img content --extract ~/recovered
```

Work from the backup, not the failing drive, from the second line on.

**A volume that is refused because of structural errors**

```
freexplorer-rs fsck practice.img content                       # see what is wrong
freexplorer-rs fsck practice.img content --fix --diff fix.fxdiff   # rehearse the repair, answer the questions
freexplorer-rs diff list practice.img --diff fix.fxdiff content    # see what it would change
freexplorer-rs fsck practice.img content --fix                 # do it for real, after a backup
```

**Mount for your own user, in the background (Linux)**

```
sudo freexplorer-rs mount disk:sdb content --rw --folder /mnt/xbox --uid $(id -u) --gid $(id -g) --background
fusermount3 -u /mnt/xbox
```

**Practise safely**

```
freexplorer-rs new-image practice.img --size 8G
freexplorer-rs format practice.img --all --dry-run
freexplorer-rs format practice.img --all --yes
freexplorer-rs mount practice.img content --rw --letter X: --hold 600
```

## Files the program makes

| file | made by | what it is |
|---|---|---|
| `NAME.sha256` | `backup` | the checksum of the backup, and the mark that it is incomplete when it is |
| `NAME.bad-sectors.txt` | `backup`, `get` with `--tolerate-read-errors` | the ranges that couldn't be read and were filled with zeros |
| `recovery-report.txt` | `recover --extract` | what each recovered file is worth |
| `lost_found\FILE000`... | `fsck --fix` | chains of clusters that belonged to nothing, kept as files |
| `lost_found\README.txt` | `fsck --fix` | which folders were taken out, and which `FILE` holds what |
| `*.fxdiff` | `--diff` | the changes of a try-out |
