//! Makes a FATX partition show up as a drive or a folder in the file manager. Windows does that
//! through WinFsp; Linux and macOS will use FUSE.
#![deny(unsafe_code)]

use std::fmt;

use fx_core::fatx::FatxVolume;

// The adapter is safe by default; the few raw FFI operations opt in at function scope.
#[cfg(windows)]
mod winfsp;
#[cfg(windows)]
use winfsp as sys;

#[cfg(unix)]
mod fuse;
#[cfg(unix)]
mod mountpoint;
#[cfg(unix)]
mod posix;
#[cfg(unix)]
use posix as sys;

#[cfg(not(any(windows, unix)))]
mod unsupported;
#[cfg(not(any(windows, unix)))]
use unsupported as sys;

#[derive(Debug)]
pub struct MountError(pub String);

impl fmt::Display for MountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for MountError {}

/// Extra choices for a mount. They only mean something on Linux and macOS, Windows leaves them be.
#[derive(Debug, Clone, Default)]
pub struct MountOptions {
    /// Who the files belong to. The user running the program unless this says otherwise.
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    /// Permission bits nobody gets, like a umask. 0o022 unless this says otherwise, which shows
    /// folders as 755 and files as 644.
    pub mask: Option<u32>,
    /// Options in the way `mount -o` takes them: allow_other, allow_root, default_permissions,
    /// noexec, nosuid, auto_unmount and so on. Anything not known is handed to FUSE as it is.
    /// Read-only or not is decided by how the volume was opened, not here.
    pub fuse_options: Vec<String>,
}

/// What would happen if a partition was mounted on a folder, found out before trying.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountPointCheck {
    /// The folder as it would be used: `~` taken as the home folder and the path made absolute.
    pub folder: std::path::PathBuf,
    /// Why mounting there fails, with what to do about it. None means it can be done.
    pub problem: Option<String>,
    /// Things to know even though it can be done.
    pub notes: Vec<String>,
    /// The folder isn't there yet, mounting makes it and unmounting takes it away again.
    pub will_create: bool,
}

/// Checks a folder somebody typed for the mount point: is it a folder, is it empty, is nothing
/// mounted on it already, and is this user allowed to use it, or make it if it's missing. None
/// for empty text (and `*`), which means the usual place and has nothing to check. Windows has
/// no mount folders, so there it is always None.
pub fn check_mount_point(text: &str) -> Option<MountPointCheck> {
    #[cfg(unix)]
    {
        mountpoint::check(text)
    }
    #[cfg(not(unix))]
    {
        let _ = text;
        None
    }
}

/// Why this user can't mount anything at all, when that's the case: FUSE is there but /dev/fuse is
/// closed to everyone but root. None when mounting is allowed, and always None on Windows.
pub fn fuse_access_problem() -> Option<String> {
    #[cfg(unix)]
    {
        mountpoint::fuse_access_problem()
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// The absolute folder the text stands for (`~` is the home folder), or None for the usual place.
pub fn resolve_mount_point(text: &str) -> Option<std::path::PathBuf> {
    #[cfg(unix)]
    {
        mountpoint::resolve(text)
    }
    #[cfg(not(unix))]
    {
        let _ = text;
        None
    }
}

/// A volume that is currently showing up on the computer. Dropping it unmounts it.
pub struct Mounted(sys::Mounted);

impl Mounted {
    /// "X:" for a drive letter, the folder's path otherwise
    pub fn mount_point(&self) -> &str {
        self.0.mount_point()
    }

    pub fn read_only(&self) -> bool {
        self.0.read_only()
    }

    /// True once something other than this program has unmounted it, `fusermount3 -u` or
    /// `umount` for instance. The volume still has to be unmounted here to save what was left.
    pub fn finished(&self) -> bool {
        #[cfg(unix)]
        {
            self.0.finished()
        }
        #[cfg(not(unix))]
        {
            false
        }
    }

    /// Takes the drive away and saves what was left unwritten. Fine to call after
    /// something else already unmounted it.
    pub fn unmount(self) -> Result<(), MountError> {
        self.0.unmount()
    }
}

/// Mounts a volume. `point` is a drive letter on Windows ("X:", or None for the next free one
/// counting down from Z) and an empty folder on the other systems.
pub fn mount(volume: FatxVolume, label: &str, point: Option<&str>) -> Result<Mounted, MountError> {
    mount_with(volume, label, point, &MountOptions::default())
}

/// Like `mount`, with the extra choices in `options`.
pub fn mount_with(
    volume: FatxVolume,
    label: &str,
    point: Option<&str>,
    options: &MountOptions,
) -> Result<Mounted, MountError> {
    #[cfg(unix)]
    {
        sys::mount_with(volume, label, point, options).map(Mounted)
    }
    #[cfg(not(unix))]
    {
        let _ = options;
        sys::mount(volume, label, point).map(Mounted)
    }
}

/// What mounting needs from the system, and the page to get it from.
pub const DRIVER_NAME: &str = sys::DRIVER_NAME;
pub const DRIVER_PAGE: &str = sys::DRIVER_PAGE;

pub fn driver_installed() -> bool {
    sys::driver_installed()
}

pub fn driver_version() -> Option<String> {
    sys::driver_version()
}
