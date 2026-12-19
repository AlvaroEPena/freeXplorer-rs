//! The drive of an Xbox 360 that lives on a USB stick.
//!
//! The console doesn't take a whole stick for itself. It leaves the file system that is on it
//! and keeps its drive in files, `Data0000`, `Data0001` and so on, in a folder called `Xbox360`.
//! Put one after another, what is in those files is what a drive would hold, with its partitions
//! at their own places, which is how this is read: as one drive that is as long as the files
//! together.
//!
//! The first two files are the console's own. How big the others are, all of them added up, is
//! written in `Data0000` as a number of 8 bytes at 0x240. This reads the files until they make
//! that much and then wants them to make exactly that, because with anything else it would be
//! guessing where things are. What is known of this comes from `fatx`, which has been used on
//! these sticks, and not from anything the console says.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use crate::device::{BlockDevice, check_range, display_path, drop_file_cache, read_exact_at, share_mode, write_all_at};

/// The folder on the stick that holds the files, which can also be given as the one to open.
pub const FOLDER: &str = "Xbox360";

/// Where in `Data0000` the total of the other files is written, 8 bytes, big endian.
const SIZE_AT: u64 = 0x240;

/// The console's own files, which come before the ones that hold the drive.
const OWN_FILES: usize = 2;

/// More files than this is nothing a console made.
const MOST_FILES: usize = 100_000;

struct DataFile {
    /// Where it begins in the drive.
    start: u64,
    length: u64,
    file: File,
}

/// The files of a USB drive, read and written as one drive.
pub struct UsbDataDevice {
    name: String,
    folder: PathBuf,
    files: Vec<DataFile>,
    length: u64,
    writable: bool,
}

fn bad(text: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, text.into())
}

/// What is in a folder under any capitalisation, because a stick that was made by the console
/// reads the same on a system that tells capitals apart as on one that doesn't.
fn child_named(dir: &Path, name: &str) -> io::Result<Option<PathBuf>> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

/// The `DataNNNN` files in a folder, by their name in lower case.
fn data_files(folder: &Path) -> io::Result<HashMap<String, PathBuf>> {
    let mut found = HashMap::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let digits = name.strip_prefix("data").unwrap_or("");
        if digits.len() == 4 && digits.bytes().all(|b| b.is_ascii_digit()) && entry.file_type()?.is_file() {
            found.insert(name, entry.path());
        }
    }
    Ok(found)
}

/// Given the folder the stick is mounted in, or the `Xbox360` folder in it, the folder that
/// holds `Data0000`.
fn folder_with_files(given: &Path) -> io::Result<PathBuf> {
    if !given.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{} isn't a folder", given.display()),
        ));
    }
    if data_files(given)?.contains_key("data0000") {
        return Ok(given.to_path_buf());
    }
    if let Some(inside) = child_named(given, FOLDER)?
        && inside.is_dir()
        && data_files(&inside)?.contains_key("data0000")
    {
        return Ok(inside);
    }
    Err(bad(format!(
        "there is no Data0000 in {} or in its {FOLDER} folder. Give the folder the USB drive is mounted in, the one that has {FOLDER} in it",
        given.display()
    )))
}

impl UsbDataDevice {
    /// Opens the drive the files in `path` make, which is the folder a stick is mounted in or
    /// the `Xbox360` folder inside it.
    pub fn open(path: impl AsRef<Path>, writable: bool) -> io::Result<Self> {
        let folder = folder_with_files(path.as_ref())?;
        let names = data_files(&folder)?;

        let first = names
            .get("data0000")
            .ok_or_else(|| bad("there is no Data0000 in the folder"))?;
        let mut size = [0u8; 8];
        {
            let file = File::open(first)?;
            if file.metadata()?.len() < SIZE_AT + 8 {
                return Err(bad(
                    "Data0000 is too short to be a console's, it doesn't say how big the drive is",
                ));
            }
            read_exact_at(&file, &mut size, SIZE_AT)?;
        }
        let wanted = u64::from_be_bytes(size);
        if wanted == 0 {
            return Err(bad(
                "Data0000 doesn't say how big the drive is, it isn't one a console made",
            ));
        }

        let mut files = Vec::new();
        let (mut start, mut data) = (0u64, 0u64);
        let mut index = 0usize;
        while index < OWN_FILES || data < wanted {
            let name = format!("data{index:04}");
            let Some(path) = names.get(&name) else {
                return Err(bad(format!(
                    "Data{index:04} is missing. Data0000 says the files after the first two hold {wanted} bytes and only {data} are there"
                )));
            };
            if index >= MOST_FILES {
                return Err(bad("there are more Data files than any console makes"));
            }
            let mut options = OpenOptions::new();
            options.read(true).write(writable);
            share_mode(&mut options, writable);
            let file = options.open(path)?;
            let length = file.metadata()?.len();
            files.push(DataFile { start, length, file });
            start += length;
            if index >= OWN_FILES {
                data += length;
            }
            index += 1;
        }
        if data != wanted {
            return Err(bad(format!(
                "the files from Data0002 on hold {data} bytes and Data0000 says {wanted}, so where things are can't be told"
            )));
        }

        let full = std::fs::canonicalize(&folder).unwrap_or(folder);
        Ok(UsbDataDevice {
            name: display_path(&full),
            folder: full,
            files,
            length: start,
            writable,
        })
    }

    /// The folder the files are in.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// How long each file is, in order.
    pub fn file_lengths(&self) -> Vec<u64> {
        self.files.iter().map(|f| f.length).collect()
    }

    /// The part of a range that is in one file: that file, where in it the range starts, and how
    /// many of the `wanted` bytes it has from there. It is never nothing, so that going through a
    /// range file by file always gets somewhere, and if the files don't cover the range, which
    /// they do when they were opened, it is an error instead of a loop that doesn't end.
    fn span(&self, at: u64, wanted: usize) -> io::Result<(&DataFile, u64, usize)> {
        let index = self.files.partition_point(|f| f.start + f.length <= at);
        let part = self
            .files
            .get(index)
            .filter(|f| f.start <= at && at - f.start < f.length)
            .ok_or_else(|| bad(format!("the files of the USB drive don't cover byte {at}")))?;
        let inside = at - part.start;
        let count = ((part.length - inside).min(wanted as u64)) as usize;
        Ok((part, inside, count))
    }
}

impl BlockDevice for UsbDataDevice {
    fn name(&self) -> &str {
        &self.name
    }

    fn len(&self) -> u64 {
        self.length
    }

    fn can_write(&self) -> bool {
        self.writable
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        check_range(&self.name, self.length, offset, buf.len())?;
        let mut done = 0;
        while done < buf.len() {
            let (part, inside, count) = self.span(offset + done as u64, buf.len() - done)?;
            read_exact_at(&part.file, &mut buf[done..done + count], inside)?;
            done += count;
        }
        Ok(())
    }

    fn write_at(&self, offset: u64, data: &[u8]) -> io::Result<()> {
        if !self.writable {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the USB drive was opened read-only",
            ));
        }
        check_range(&self.name, self.length, offset, data.len())?;
        let mut done = 0;
        while done < data.len() {
            let (part, inside, count) = self.span(offset + done as u64, data.len() - done)?;
            write_all_at(&part.file, &data[done..done + count], inside)?;
            done += count;
        }
        Ok(())
    }

    fn flush(&self) -> io::Result<()> {
        if self.writable {
            for part in &self.files {
                part.file.sync_data()?;
            }
        }
        Ok(())
    }

    fn drop_cache(&self) -> io::Result<bool> {
        self.flush()?;
        let mut asked = false;
        for part in &self.files {
            asked |= drop_file_cache(&part.file)?;
        }
        Ok(asked)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use tempfile::TempDir;

    /// A stick as the console leaves it: the two files of its own, then the ones with the data.
    /// Gives the folder it is mounted in.
    pub(crate) fn fake_stick(own: [u64; 2], data: &[u64]) -> TempDir {
        let dir = TempDir::new().unwrap();
        let folder = dir.path().join(FOLDER);
        std::fs::create_dir(&folder).unwrap();
        let sizes: Vec<u64> = own.iter().chain(data).copied().collect();
        for (i, length) in sizes.iter().enumerate() {
            let file = File::create(folder.join(format!("Data{i:04}"))).unwrap();
            file.set_len(*length).unwrap();
        }
        let total: u64 = data.iter().sum();
        let file = OpenOptions::new().write(true).open(folder.join("Data0000")).unwrap();
        write_all_at(&file, &total.to_be_bytes(), SIZE_AT).unwrap();
        dir
    }

    const MIB: u64 = 1 << 20;

    #[test]
    fn the_files_are_one_drive_as_long_as_they_are_together() {
        let dir = fake_stick([MIB, MIB], &[4 * MIB, 4 * MIB, 3 * MIB]);
        let device = UsbDataDevice::open(dir.path(), false).unwrap();
        assert_eq!(device.len(), 13 * MIB);
        assert_eq!(device.file_lengths(), [MIB, MIB, 4 * MIB, 4 * MIB, 3 * MIB]);
        assert!(!device.can_write());
        assert_eq!(device.sector_size(), 512);
    }

    #[test]
    fn it_opens_from_the_stick_or_from_the_folder_in_it_and_whatever_the_capitals() {
        let dir = fake_stick([MIB, MIB], &[2 * MIB]);
        let inside = dir.path().join(FOLDER);
        assert_eq!(UsbDataDevice::open(&inside, false).unwrap().len(), 4 * MIB);
        assert_eq!(UsbDataDevice::open(dir.path(), false).unwrap().len(), 4 * MIB);

        let renamed = TempDir::new().unwrap();
        std::fs::rename(&inside, renamed.path().join("XBOX360")).unwrap();
        for (i, name) in ["DATA0000", "data0001", "Data0002"].iter().enumerate() {
            let from = renamed.path().join("XBOX360").join(format!("Data{i:04}"));
            std::fs::rename(from, renamed.path().join("XBOX360").join(name)).unwrap();
        }
        assert_eq!(UsbDataDevice::open(renamed.path(), false).unwrap().len(), 4 * MIB);
    }

    #[test]
    fn what_is_written_across_files_reads_back_and_lands_in_each() {
        // Data0000 and Data0001 are 1 MiB each, Data0002 and Data0003 are 2 MiB each
        let dir = fake_stick([MIB, MIB], &[2 * MIB, 2 * MIB]);
        let device = UsbDataDevice::open(dir.path(), true).unwrap();
        // from the last 100 bytes of Data0001, over the whole of Data0002, into Data0003
        let at = 2 * MIB - 100;
        let data: Vec<u8> = (0..3 * MIB as usize).map(|i| (i % 251) as u8).collect();
        device.write_at(at, &data).unwrap();
        device.flush().unwrap();

        let mut back = vec![0u8; data.len()];
        device.read_at(at, &mut back).unwrap();
        assert!(back == data);

        let folder = dir.path().join(FOLDER);
        let read = |name: &str| std::fs::read(folder.join(name)).unwrap();
        let (first, second, third, fourth) = (read("Data0000"), read("Data0001"), read("Data0002"), read("Data0003"));
        let m = MIB as usize;
        // the first file, and the start of the second, weren't written to
        assert!(first[..0x240].iter().all(|&b| b == 0));
        assert!(second[..m - 100].iter().all(|&b| b == 0));
        // each of the others got exactly its part
        assert!(second[m - 100..] == data[..100]);
        assert!(third[..] == data[100..100 + 2 * m]);
        assert!(fourth[..m - 100] == data[100 + 2 * m..]);
        assert!(fourth[m - 100..].iter().all(|&b| b == 0));
    }

    #[test]
    fn reading_one_byte_at_every_edge_between_files_gives_the_right_one() {
        let dir = fake_stick([4096, 4096], &[8192, 8192]);
        let device = UsbDataDevice::open(dir.path(), true).unwrap();
        let all: Vec<u8> = (0..24576usize).map(|i| (i * 7 % 256) as u8).collect();
        device.write_at(0, &all).unwrap();
        for edge in [4096u64, 8192, 16384] {
            for at in [edge - 1, edge, edge + 1] {
                let mut one = [0u8];
                device.read_at(at, &mut one).unwrap();
                assert_eq!(one[0], all[at as usize], "byte {at}");
            }
        }
        let mut last = [0u8];
        device.read_at(24575, &mut last).unwrap();
        assert_eq!(last[0], all[24575]);
    }

    #[test]
    fn a_read_only_drive_cant_be_written_and_nothing_goes_past_the_end() {
        let dir = fake_stick([MIB, MIB], &[MIB]);
        let device = UsbDataDevice::open(dir.path(), false).unwrap();
        assert_eq!(
            device.write_at(0, &[1]).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        let writable = UsbDataDevice::open(dir.path(), true).unwrap();
        assert!(writable.write_at(3 * MIB - 1, &[1, 2]).is_err());
        let mut buf = [0u8; 2];
        assert!(writable.read_at(3 * MIB - 1, &mut buf).is_err());
        writable.read_at(3 * MIB - 2, &mut buf).unwrap();
    }

    #[test]
    fn files_that_hold_more_than_data0000_says_are_refused_with_the_numbers() {
        let dir = fake_stick([MIB, MIB], &[2 * MIB, 2 * MIB]);
        // the last file is longer than it was, so the data goes past what Data0000 says
        let long = OpenOptions::new()
            .write(true)
            .open(dir.path().join(FOLDER).join("Data0003"))
            .unwrap();
        long.set_len(3 * MIB).unwrap();
        let err = UsbDataDevice::open(dir.path(), false).err().unwrap();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        let text = err.to_string();
        assert!(
            text.contains(&format!("hold {} bytes and Data0000 says {}", 5 * MIB, 4 * MIB)),
            "{text}"
        );
    }

    #[test]
    fn files_that_hold_less_than_data0000_says_are_refused_with_the_numbers() {
        let dir = fake_stick([MIB, MIB], &[2 * MIB, 2 * MIB]);
        // one file is shorter than it was
        let short = OpenOptions::new()
            .write(true)
            .open(dir.path().join(FOLDER).join("Data0003"))
            .unwrap();
        short.set_len(MIB).unwrap();
        let err = UsbDataDevice::open(dir.path(), false).err().unwrap();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        let text = err.to_string();
        assert!(
            text.contains(&format!("{}", 3 * MIB)) && text.contains(&format!("{}", 4 * MIB)),
            "{text}"
        );
    }

    #[test]
    fn a_missing_file_is_named() {
        let dir = fake_stick([MIB, MIB], &[2 * MIB, 2 * MIB]);
        std::fs::remove_file(dir.path().join(FOLDER).join("Data0003")).unwrap();
        let err = UsbDataDevice::open(dir.path(), false).err().unwrap();
        assert!(err.to_string().contains("Data0003 is missing"), "{err}");

        std::fs::remove_file(dir.path().join(FOLDER).join("Data0001")).unwrap();
        let err = UsbDataDevice::open(dir.path(), false).err().unwrap();
        assert!(err.to_string().contains("Data0001 is missing"), "{err}");
    }

    #[test]
    fn a_folder_that_isnt_a_stick_is_said_not_to_be_one() {
        let dir = TempDir::new().unwrap();
        let err = UsbDataDevice::open(dir.path(), false).err().unwrap();
        assert!(err.to_string().contains("there is no Data0000"), "{err}");
        assert!(err.to_string().contains(FOLDER), "{err}");

        let not_a_folder = dir.path().join("file.bin");
        std::fs::write(&not_a_folder, b"x").unwrap();
        assert_eq!(
            UsbDataDevice::open(&not_a_folder, false).err().unwrap().kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn data_files_that_dont_say_how_big_the_drive_is_are_refused() {
        let dir = fake_stick([MIB, MIB], &[MIB]);
        let first = OpenOptions::new()
            .write(true)
            .open(dir.path().join(FOLDER).join("Data0000"))
            .unwrap();
        write_all_at(&first, &0u64.to_be_bytes(), SIZE_AT).unwrap();
        let err = UsbDataDevice::open(dir.path(), false).err().unwrap();
        assert!(err.to_string().contains("doesn't say how big"), "{err}");

        // too short to have the number at all
        first.set_len(100).unwrap();
        let err = UsbDataDevice::open(dir.path(), false).err().unwrap();
        assert!(err.to_string().contains("too short"), "{err}");
    }
}
