# The window

**English** · [Español](es/GUI.md)

`freexplorer-rs-gui` is the same program with buttons. Light or dark mode is the switch at the top right, and the
window remembers it and what is chosen in *Mount options* for the next time. *Allow writing when mounting* is not
remembered: it always starts off. Everything the window does is done by the same code as the
[command line](CLI.md), so the two always agree.

![The window in light mode](../screenshots/light.png)

## Starting it

```
freexplorer-rs-gui [backup-file ...] [--no-elevate]
```

Opening a real drive needs administrator rights. On Windows the window asks for them once, when it starts
(`--no-elevate` skips that, for looking at image files only); on Linux and macOS start it with `sudo`, or on Linux give
your user access to the drive with a udev rule (see [BUILDING.md](BUILDING.md#running-without-root-linux)). Any file
named on the command line is opened like one loaded with *Load backup...*.

The settings (dark mode and what is chosen in *Mount options*) are kept in `settings.json` in a folder called
`freeXplorer-rs` in `%APPDATA%` on Windows, `~/Library/Application Support` on macOS, and `$XDG_CONFIG_HOME` (or
`~/.config`) on Linux. Deleting the file puts everything back to the start.

## The layout

- **Left, Drives.** Every disk the computer has, and the backups and USB drives you add. Click one to select it.
- **Right, partitions.** The partitions of the selected drive: name, size, format, offset and status (mounted,
  needs formatting, not FATX...). A mounted partition's row turns green.
- **Bottom,** the progress of what is running, with *Stop* where it can be stopped, and messages.
- **Top right,** the *Dark mode* switch and the **driver** button. Its dot is green and it says *Driver installed* when
  the driver mounting needs (WinFsp, FUSE 3, macFUSE) is there, amber when it says *Installing driver...* or *Restart
  needed*, and red when it says *Install driver*. Click it when it is red to install it (on Linux with apt, dnf, pacman
  or zypper; on macOS it opens the macFUSE download page), or click it otherwise to read the details. Hover over it for
  the same details.

The drives that could hurt you (the one the computer runs from, or any with drive letters or mounted file systems)
can't be written to from the window.

## The buttons

### Top row

| button | what it does | command line |
|---|---|---|
| **Load backup...** | adds a backup (or any image) file to the list of drives, so you can look inside. You can also start the program with the file's name | an image as the target |
| **Load USB drive...** | adds a USB stick a console set up: pick the folder it is mounted in, the one with the `Xbox360` folder | the folder as the target |
| **Create backup...** | saves the whole selected drive to one file, with a `.sha256` beside it. Options: read it back afterwards and compare (slower), and *Keep going past parts of the drive that can't be read* (saves them as zeros, writes a `.bad-sectors.txt` and marks the backup incomplete) | `backup` |
| **Restore backup...** | writes a backup onto another drive to make it an exact clone. Erases the target: you type its name first. An incomplete backup says so and needs *Restore it anyway, I accept that parts of it are missing* ticked. *Keep this drive's own security sector* leaves the target's first 512 KB | `restore` |
| **Refresh** | looks for disks again (after you plug one in) | `list` |

### Second row

| button | what it does | command line |
|---|---|---|
| **Mount** | shows the selected partition as a new drive in This PC (Windows) or as a folder (Linux, macOS). Read-only unless *Allow writing when mounting* is ticked | `mount` |
| **Unmount** | unmounts it. Do this before you unplug the drive. If something else unmounts it (`fusermount3 -u`, `umount`), the row notices within a second and saves what was left to write (Linux and macOS) | |
| **Open in Explorer** / **Open folder** | opens the mounted partition in the file manager | |
| **Allow writing when mounting** | tick it to write to the mount. Off every time the program starts | `--rw` |
| **Mount options...** | see below | `--diff`, `--cutname`, `--folder`, `--uid`, `--gid`, `--mask` |
| **Try-out changes...** | appears while try-out mode is on: review, apply or discard the changes. See below | `diff list`, `diff apply`, `diff discard` |
| **Check** | looks for damage in the selected partition (read-only). Looks through the changes file too while try-out mode is on | `fsck` (without `--fix`) |
| **Label...** | shows the volume label and changes it (15 characters at most; empty removes it). Needs the partition unmounted | `label` |
| **Format...** | erases partitions. See below | `format` |

Repairing a damaged volume (`fsck --fix`), looking for deleted files (`recover`), and copying files with a command
(`get`, `put`) are command line only for now. Once a partition is mounted, copying is done in the file manager.

## Mount options

*Mount options...* holds what applies the next time you press Mount (the same as the command line options of the
same names).

- **Where to mount it** (Linux and macOS): a folder typed or picked with *Browse...*, such as `/mnt/xbox`. Empty keeps
  the usual place, a folder named after the partition inside `freeXplorer-rs` in your home folder. Right under the
  field the window says whether the folder can be used: it has to be a folder, empty, with nothing mounted on it, and
  either yours or one the program is allowed to make (a folder that doesn't exist is made when mounting and taken away
  when unmounting). When it can't be used it says why and what to do, for instance `sudo mkdir -p /mnt/xbox && sudo
  chown $USER /mnt/xbox` for a folder in `/mnt`, or starting the program with sudo. It also says so when the user isn't
  allowed to use FUSE at all (`/dev/fuse` closed to everyone but root).
- **Try-out mode: keep the changes in a separate file and leave the drive alone.** With *Allow writing* ticked you can
  copy, delete and rename in the file manager on a real drive without risk. A small *Try-out* note shows next to the
  button while it's on. Pick where to keep the changes (`.fxdiff`); a file that exists is used again, with its changes in
  it, and it only fits the drive it was made for (the same drive through another port or adapter, with 512- or
  4096-byte sectors, still fits).
- **Shorten names longer than 42 characters**, so the file manager can store them: they become the start of the name,
  a `~` and a short code.
- **Who the files belong to** (Linux and macOS): owner and group as numbers, and a permission mask. When started with
  sudo, the owner and group start as the person who ran sudo.

## Try-out changes

While try-out mode is on, *Try-out changes...* opens what can be done with the file once the drive's partitions are
unmounted:

- **Review changes** lists the files and folders that were added, changed or removed, compared with the drive.
  Nothing is changed. It reads every file, so a big drive takes a while, and it can be stopped.
- **Apply to the drive...** makes a backup of the whole drive and checks it, writes the changes to the drive, and checks
  the drive again. A real drive needs its name typed, a backup file a tick. Keep the backup on another physical drive.
  If it is interrupted, apply again with the same file: it goes on from where it stopped. Once writing starts it can't
  be stopped, because a half written drive is worse than a finished one.
- **Discard changes...** deletes the changes file. The drive isn't touched, you just lose the changes.

## Format

*Format...* erases partitions, and you have to type the disk's name first.

- **Format the drive** erases the partitions you tick: Content and the Xbox 1 Compatibility partition, plus the system
  partitions if the drive doesn't have them. *Limit Content to (GB)* leaves the rest unused, and the cluster size can
  be chosen.
- **Only the Xbox 1 Compatibility partition** makes it if the drive hasn't got one, or erases it and makes it again.
  Nothing else is touched. There is a tick to format it in the original Xbox (little endian) style.

Not for USB sticks: they are formatted with the console.

## Which drives show up

The disks of the computer, the backups and USB drives you loaded, and memory units and devkit drives that are
recognised. A drive addressed in 4096-byte sectors is listed with a note (usually the adapter's 4K mode); it works
the same.
