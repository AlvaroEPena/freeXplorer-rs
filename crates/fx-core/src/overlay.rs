//! A writable layer on top of a device that is only ever read.
//!
//! FXDIFF02 binds the changes file to the base device's exact length and to a SHA-256 sample of
//! what is stored at five places on it, always at multiples of 4096 (and to a caller-supplied
//! identity key, which says what kind of drive it is and nothing about how it is connected, so the
//! same drive plugged in elsewhere, or an image that was moved, still fits). The sector size the
//! drive is addressed in is not part of that: the same drive behind an adapter that shows 512-byte
//! sectors and behind one that shows 4096-byte ones is the same drive, and the bytes are what
//! count. Files made by earlier versions, which did hash the sector size, still open, with the
//! sector size that their header keeps. A note about the drive and its
//! connection is kept in the header for people to read, and is never compared. Each changed 4 KiB chunk also stores a
//! SHA-256 of the original chunk and a SHA-256 of the replacement bytes. This lets `apply`
//! preflight every block before touching the base device and reject stale or damaged changes.
//!
//! The base device is never written by the overlay itself. A changes file is not a transaction
//! log for a physical disk: applying it can still be interrupted, so callers must make and keep
//! a verified backup before applying it.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use sha2::{Digest, Sha256};

use crate::device::{BlockDevice, Device, check_range, read_exact_at, write_all_at};

const MAGIC: &[u8; 8] = b"FXDIFF02";
const LEGACY_MAGIC: &[u8; 8] = b"FXDIFF01";
const HEADER: u64 = 4096;
const CHUNK: u64 = 4096;
const HEADER_FIELDS: usize = 56;
const HEADER_HASH_END: usize = 88;
// A note about the drive, after the checksummed fields: a SHA-256 of it, its length and the text.
// Older readers don't look there, and files that never had one have zeros in that place.
const NOTE_HASH_AT: usize = 88;
const NOTE_LEN_AT: usize = 120;
const NOTE_AT: usize = 122;
const NOTE_MAX: usize = 1024;
const RECORD_HASH_OFFSET: u64 = 72;
const RECORD_PREFIX: u64 = 104; // chunk number + two SHA-256 hashes + record checksum
const RECORD: u64 = RECORD_PREFIX + CHUNK;
const SAMPLE_BYTES: usize = 64 * 1024;
/// The places that tell drives apart are multiples of this, whatever the sectors of the drive are.
const SAMPLE_ALIGN: u64 = 4096;
const FLUSH_EVERY: u64 = 16 << 20;

#[derive(Clone)]
struct RecordMeta {
    at: u64,
    original_hash: [u8; 32],
}

struct State {
    file: File,
    /// chunk number -> location and SHA-256 of the unmodified base chunk
    index: HashMap<u64, RecordMeta>,
    records: u64,
}

pub struct OverlayDevice {
    base: Device,
    name: String,
    path: PathBuf,
    length: u64,
    identity: String,
    identity_hash: [u8; 32],
    /// how the places that tell drives apart are chosen and hashed in the hash above
    scheme: Scheme,
    /// what the file says about the drive it was made for, when it says anything
    made_for: Option<String>,
    /// the same words for the drive it is used with now
    connected_as: String,
    /// The drive no longer looks like it did when the changes were kept because an attempt to apply
    /// them was interrupted. It was checked block by block, so the rest can still be written.
    resuming: bool,
    writable: bool,
    state: Mutex<State>,
}

/// Where a drive stands against the blocks a changes file would write. Each block is either as
/// it was when the changes were kept, already as the changes make it, or something else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AppliedState {
    pub total: usize,
    /// blocks still as they were, so they still have to be written
    pub untouched: usize,
    /// blocks that already are what the changes make them, written by an earlier attempt
    pub applied: usize,
    /// blocks that are neither: the drive was changed some other way
    pub other: usize,
}

impl AppliedState {
    /// An earlier attempt was interrupted: some blocks were written and the rest weren't.
    pub fn is_partly_applied(&self) -> bool {
        self.other == 0 && self.applied > 0 && self.untouched > 0
    }

    /// Everything the changes make is on the drive already.
    pub fn is_fully_applied(&self) -> bool {
        self.total > 0 && self.other == 0 && self.untouched == 0
    }
}

enum ChunkState {
    Untouched,
    Applied,
    Other,
}

/// What a changes file is tied to, and what it says about the drive it was made for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveIdentity {
    /// What new changes files are tied to, together with the length and what is stored on the
    /// drive. It names the kind of drive and nothing about how it is connected, or about the
    /// sectors it is addressed in.
    pub key: String,
    /// How earlier versions described the same drive, so the changes files they made still open.
    pub earlier: Vec<String>,
    /// Words about the drive and how it is connected, kept in new changes files for the person to
    /// read. They are shown, never compared, so the same drive on another port still fits.
    pub note: String,
}

impl DriveIdentity {
    pub fn plain(key: impl Into<String>) -> DriveIdentity {
        DriveIdentity {
            key: key.into(),
            earlier: Vec::new(),
            note: String::new(),
        }
    }
}

fn bad(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// How the places that tie a changes file to a drive are chosen and hashed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scheme {
    /// What new files use. The places are multiples of 4096 whatever the sectors of the drive are,
    /// and the sector size is not hashed, so the same drive behind an adapter that shows 512-byte
    /// sectors and behind one that shows 4096-byte ones is the same drive.
    V3,
    /// What files made by earlier versions use: the sector size the drive had then is hashed and
    /// the places are multiples of it. The header of such a file keeps that sector size, so it
    /// can be checked with it, and not with the one the drive shows now.
    V2 { sector: u32 },
}

impl Scheme {
    fn align(self) -> u64 {
        match self {
            Scheme::V3 => SAMPLE_ALIGN,
            Scheme::V2 { sector } => sector.max(1) as u64,
        }
    }
}

/// What is stored at a few places spread across a device, read once so that several identities
/// can be tried against it.
struct Samples {
    length: u64,
    parts: Vec<(u64, Vec<u8>)>,
}

fn read_samples(base: &dyn BlockDevice, align: u64) -> io::Result<Samples> {
    let align = align.max(1);
    let mut parts = Vec::new();
    if !base.is_empty() {
        let sample_size = base.len().min(SAMPLE_BYTES as u64) as usize;
        let last_start = base.len().saturating_sub(sample_size as u64);
        let candidates = [0, base.len() / 4, base.len() / 2, (base.len() / 4) * 3, last_start];
        let mut positions = Vec::new();
        for pos in candidates {
            let aligned = pos / align * align;
            let aligned = aligned.min(last_start);
            if !positions.contains(&aligned) {
                positions.push(aligned);
            }
        }
        for pos in positions {
            let count = (base.len() - pos).min(sample_size as u64) as usize;
            let mut sample = vec![0u8; count];
            base.read_at(pos, &mut sample)?;
            parts.push((pos, sample));
        }
    }
    Ok(Samples {
        length: base.len(),
        parts,
    })
}

/// Hashes the identity key plus the samples. The per-chunk original hashes below provide the
/// stronger, exact check for every block that will be overwritten.
fn hash_identity(samples: &Samples, identity: &str, scheme: Scheme) -> [u8; 32] {
    let mut hasher = Sha256::new();
    match scheme {
        Scheme::V3 => hasher.update(b"freeXplorer-rs device identity v3\0"),
        Scheme::V2 { .. } => hasher.update(b"freeXplorer-rs device identity v2\0"),
    }
    hasher.update(identity.as_bytes());
    hasher.update(samples.length.to_le_bytes());
    if let Scheme::V2 { sector } = scheme {
        hasher.update(sector.to_le_bytes());
    }
    for (pos, sample) in &samples.parts {
        hasher.update(pos.to_le_bytes());
        hasher.update((sample.len() as u64).to_le_bytes());
        hasher.update(sample);
    }
    hasher.finalize().into()
}

/// Reads the places of a device once for each way of choosing them, so that several identities
/// can be tried without reading the drive again.
struct SampleCache<'a> {
    base: &'a dyn BlockDevice,
    read: Vec<(u64, Samples)>,
}

impl<'a> SampleCache<'a> {
    fn new(base: &'a dyn BlockDevice) -> Self {
        SampleCache { base, read: Vec::new() }
    }

    fn hash(&mut self, identity: &str, scheme: Scheme) -> io::Result<[u8; 32]> {
        let align = scheme.align();
        let at = match self.read.iter().position(|(kept, _)| *kept == align) {
            Some(at) => at,
            None => {
                self.read.push((align, read_samples(self.base, align)?));
                self.read.len() - 1
            }
        };
        Ok(hash_identity(&self.read[at].1, identity, scheme))
    }
}

fn device_identity_hash(base: &dyn BlockDevice, identity: &str, scheme: Scheme) -> io::Result<[u8; 32]> {
    SampleCache::new(base).hash(identity, scheme)
}

/// Where `base` stands against the first `records` records of a changes file, without a
/// device built from it: for telling why it doesn't fit.
fn applied_state_of_file(file: &File, records: usize, base: &dyn BlockDevice) -> io::Result<AppliedState> {
    let mut state = AppliedState {
        total: records,
        ..AppliedState::default()
    };
    for i in 0..records as u64 {
        let (chunk, original_hash, data) = read_record(file, HEADER + i * RECORD)?;
        if chunk.checked_mul(CHUNK).is_none_or(|start| start >= base.len()) {
            return Err(bad("a record in the changes file is outside the device"));
        }
        match chunk_state(base, chunk, &original_hash, &data)? {
            ChunkState::Untouched => state.untouched += 1,
            ChunkState::Applied => state.applied += 1,
            ChunkState::Other => state.other += 1,
        }
    }
    Ok(state)
}

/// A note as it is kept: one line, not longer than the space for it.
fn tidy_note(note: &str) -> String {
    let mut text: String = note.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    text = text.trim().to_string();
    while text.len() > NOTE_MAX {
        text.pop();
    }
    text
}

fn note_hash(text: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"freeXplorer-rs changes note\0");
    hasher.update(text.as_bytes());
    hasher.finalize().into()
}

/// The note kept in a header, if there is one that is intact.
fn read_note(header: &[u8]) -> Option<String> {
    let len = u16::from_le_bytes(header[NOTE_LEN_AT..NOTE_LEN_AT + 2].try_into().unwrap()) as usize;
    if len == 0 || len > NOTE_MAX {
        return None;
    }
    let text = std::str::from_utf8(&header[NOTE_AT..NOTE_AT + len]).ok()?;
    (header[NOTE_HASH_AT..NOTE_HASH_AT + 32] == note_hash(text)).then(|| text.to_string())
}

/// `sector_size` is what the drive was addressed in when the file was made. It is kept for people
/// and for the files of earlier versions, which hashed it. It is never compared for new files.
fn header(identity_hash: [u8; 32], length: u64, sector_size: u32, note: &str) -> Vec<u8> {
    let mut bytes = vec![0u8; HEADER as usize];
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..16].copy_from_slice(&length.to_le_bytes());
    bytes[16..20].copy_from_slice(&sector_size.to_le_bytes());
    bytes[20..24].copy_from_slice(&(CHUNK as u32).to_le_bytes());
    bytes[24..56].copy_from_slice(&identity_hash);
    let digest = sha256(&bytes[..HEADER_FIELDS]);
    bytes[56..HEADER_HASH_END].copy_from_slice(&digest);
    let note = tidy_note(note);
    if !note.is_empty() {
        bytes[NOTE_HASH_AT..NOTE_HASH_AT + 32].copy_from_slice(&note_hash(&note));
        bytes[NOTE_LEN_AT..NOTE_LEN_AT + 2].copy_from_slice(&(note.len() as u16).to_le_bytes());
        bytes[NOTE_AT..NOTE_AT + note.len()].copy_from_slice(note.as_bytes());
    }
    bytes
}

fn read_chunk(base: &dyn BlockDevice, chunk: u64) -> io::Result<Vec<u8>> {
    let start = chunk.checked_mul(CHUNK).ok_or_else(|| bad("chunk offset overflow"))?;
    if start >= base.len() {
        return Err(bad("chunk is outside the base device"));
    }
    let valid = (base.len() - start).min(CHUNK) as usize;
    let mut data = vec![0u8; CHUNK as usize];
    base.read_at(start, &mut data[..valid])?;
    Ok(data)
}

fn chunk_state(base: &dyn BlockDevice, chunk: u64, original_hash: &[u8; 32], data: &[u8]) -> io::Result<ChunkState> {
    let current = read_chunk(base, chunk)?;
    Ok(if sha256(&current) == *original_hash {
        ChunkState::Untouched
    } else if current == data {
        ChunkState::Applied
    } else {
        ChunkState::Other
    })
}

fn record_hash(chunk: u64, original_hash: &[u8; 32], replacement_hash: &[u8; 32], data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(chunk.to_le_bytes());
    hasher.update(original_hash);
    hasher.update(replacement_hash);
    hasher.update(data);
    hasher.finalize().into()
}

fn read_record(file: &File, at: u64) -> io::Result<(u64, [u8; 32], Vec<u8>)> {
    let mut prefix = [0u8; RECORD_PREFIX as usize];
    read_exact_at(file, &mut prefix, at)?;
    let chunk = u64::from_le_bytes(prefix[..8].try_into().unwrap());
    let original_hash: [u8; 32] = prefix[8..40].try_into().unwrap();
    let replacement_hash: [u8; 32] = prefix[40..72].try_into().unwrap();
    let kept_record_hash: [u8; 32] = prefix[72..104].try_into().unwrap();
    let mut data = vec![0u8; CHUNK as usize];
    read_exact_at(file, &mut data, at + RECORD_PREFIX)?;
    if sha256(&data) != replacement_hash {
        return Err(bad(format!(
            "changes file has a damaged replacement block at chunk {chunk}"
        )));
    }
    if record_hash(chunk, &original_hash, &replacement_hash, &data) != kept_record_hash {
        return Err(bad(format!(
            "changes file has damaged record metadata at chunk {chunk}"
        )));
    }
    Ok((chunk, original_hash, data))
}

impl OverlayDevice {
    /// Compatibility helper for core tests and callers without separate device metadata. CLI
    /// and GUI callers should use `open_with_identity` with the enumerated physical disk or
    /// canonical image identity.
    pub fn open(base: Device, path: impl AsRef<Path>) -> io::Result<OverlayDevice> {
        let identity = format!("device-name:{}", base.name());
        Self::open_with_identity(base, path, &identity)
    }

    /// Opens or creates an overlay. `identity` must describe the kind of disk/image, not the
    /// path to the changes file. The base is only ever read by this object.
    pub fn open_with_identity(base: Device, path: impl AsRef<Path>, identity: &str) -> io::Result<OverlayDevice> {
        Self::open_mode(base, path.as_ref(), &DriveIdentity::plain(identity), true)
    }

    /// Opens an existing changes file without write access. Incomplete trailing records are
    /// rejected rather than repaired, so read-only inspection and `put --dry-run` never alter it.
    pub fn open_read_only_with_identity(
        base: Device,
        path: impl AsRef<Path>,
        identity: &str,
    ) -> io::Result<OverlayDevice> {
        Self::open_mode(base, path.as_ref(), &DriveIdentity::plain(identity), false)
    }

    /// Like `open_with_identity`, with what the drive is called now and how earlier versions
    /// called it, so that changes files made by them still open.
    pub fn open_with_drive(
        base: Device,
        path: impl AsRef<Path>,
        identity: &DriveIdentity,
    ) -> io::Result<OverlayDevice> {
        Self::open_mode(base, path.as_ref(), identity, true)
    }

    /// Like `open_read_only_with_identity`, with what `open_with_drive` takes.
    pub fn open_read_only_with_drive(
        base: Device,
        path: impl AsRef<Path>,
        identity: &DriveIdentity,
    ) -> io::Result<OverlayDevice> {
        Self::open_mode(base, path.as_ref(), identity, false)
    }

    fn open_mode(base: Device, path: &Path, drive: &DriveIdentity, writable: bool) -> io::Result<OverlayDevice> {
        Self::open_scheme(base, path, drive, writable, Scheme::V3)
    }

    /// `new_files` is how a file that doesn't exist yet is tied to the drive. Only the tests ask
    /// for anything but the usual one, to make files like the ones earlier versions made.
    fn open_scheme(
        base: Device,
        path: &Path,
        drive: &DriveIdentity,
        writable: bool,
        new_files: Scheme,
    ) -> io::Result<OverlayDevice> {
        if path.exists() && std::fs::canonicalize(path).ok() == std::fs::canonicalize(base.name()).ok() {
            return Err(bad("the changes file cannot be the base device or image"));
        }
        let length = base.len();
        let mut samples = SampleCache::new(base.as_ref());
        let sector_size = base.sector_size();
        let connected_as = tidy_note(&drive.note);
        // what the file is tied to: the current identity for a new file, and for an existing one
        // whichever of the current and earlier identities it was made with
        let mut identity = drive.key.clone();
        let mut scheme = new_files;
        let mut identity_hash = samples.hash(&identity, scheme)?;
        let mut made_for = (!connected_as.is_empty()).then(|| connected_as.clone());
        let mut resuming = false;

        let existing = match std::fs::metadata(path) {
            Ok(m) => m.len(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
            Err(e) => return Err(e),
        };
        if !writable && existing == 0 {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} is not an existing changes file", path.display()),
            ));
        }
        let mut file_options = OpenOptions::new();
        file_options.read(true).write(writable).create(writable).truncate(false);
        let file = file_options.open(path)?;

        let mut index = HashMap::new();
        let mut records = 0u64;
        if existing == 0 {
            let bytes = header(identity_hash, length, sector_size, &connected_as);
            write_all_at(&file, &bytes, 0)?;
            file.sync_all()?;
        } else {
            if existing < HEADER {
                return Err(bad(format!(
                    "{} isn't a complete FXDIFF02 changes file",
                    path.display()
                )));
            }
            let mut bytes = vec![0u8; HEADER as usize];
            read_exact_at(&file, &mut bytes, 0)?;
            if &bytes[..8] == LEGACY_MAGIC {
                return Err(bad(format!(
                    "{} uses legacy FXDIFF01 format, which cannot be safely applied; create a new changes file",
                    path.display()
                )));
            }
            if &bytes[..8] != MAGIC {
                return Err(bad(format!("{} isn't a freeXplorer changes file", path.display())));
            }
            let kept_length = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
            let kept_sector = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
            let kept_chunk = u32::from_le_bytes(bytes[20..24].try_into().unwrap());
            let kept_identity: [u8; 32] = bytes[24..56].try_into().unwrap();
            let kept_header_hash: [u8; 32] = bytes[56..88].try_into().unwrap();
            if sha256(&bytes[..HEADER_FIELDS]) != kept_header_hash {
                return Err(bad("changes file header checksum does not match"));
            }
            if kept_chunk as u64 != CHUNK {
                return Err(bad("this changes file was made with a different chunk size"));
            }
            if kept_length != length {
                return Err(bad(format!(
                    "{} was made for a drive of {kept_length} bytes, and {} has {length} bytes; it cannot be used with it",
                    path.display(),
                    base.name()
                )));
            }
            if kept_identity != identity_hash {
                // Made by an earlier version, which tied it to the sector size the drive had, and
                // the first ones also to how it was connected. The sector size it was made with is
                // in its header, so it is tried with that one and not with the one the drive shows
                // now, and the same drive behind another adapter still fits.
                let earlier_scheme = Scheme::V2 { sector: kept_sector };
                let mut found = None;
                for key in std::iter::once(&drive.key).chain(&drive.earlier) {
                    if samples.hash(key, earlier_scheme)? == kept_identity {
                        found = Some(key.clone());
                        break;
                    }
                }
                match found {
                    Some(key) => {
                        identity = key;
                        scheme = earlier_scheme;
                        identity_hash = kept_identity;
                    }
                    None => {
                        // an attempt to apply these changes that stopped half way also changes what is
                        // stored, so before saying it is another drive the blocks are looked at
                        let complete = ((existing - HEADER) / RECORD) as usize;
                        let state = applied_state_of_file(&file, complete, base.as_ref())?;
                        if state.is_fully_applied() {
                            return Err(bad(format!(
                                "{} was already applied to {}: everything it changes is on it. There is nothing left to do, it can be discarded",
                                path.display(),
                                base.name()
                            )));
                        }
                        if !state.is_partly_applied() {
                            return Err(bad(format!(
                                "{} doesn't fit {}: what is stored on it at the places looked at to tell drives apart isn't what was there when the changes were kept. It's a different drive/image, or this one was written to since (by a console, or by applying these changes)",
                                path.display(),
                                base.name()
                            )));
                        }
                        if writable {
                            return Err(bad(format!(
                                "{} was partly applied to {} ({} of {} blocks are written) and was interrupted. Finish applying it before changing anything else",
                                path.display(),
                                base.name(),
                                state.applied,
                                state.total
                            )));
                        }
                        resuming = true;
                        identity_hash = kept_identity;
                    }
                }
            }
            made_for = read_note(&bytes);

            let complete_bytes = existing - HEADER;
            records = complete_bytes / RECORD;
            let remainder = complete_bytes % RECORD;
            let mut seen = std::collections::HashSet::new();
            for i in 0..records {
                let at = HEADER + i * RECORD;
                let (chunk, original_hash, _) = read_record(&file, at)?;
                if chunk.checked_mul(CHUNK).is_none_or(|start| start >= length) {
                    return Err(bad(format!(
                        "{} is damaged, it has a chunk outside the base device",
                        path.display()
                    )));
                }
                if !seen.insert(chunk) {
                    return Err(bad(format!("{} contains duplicate chunk records", path.display())));
                }
                index.insert(chunk, RecordMeta { at, original_hash });
            }
            // A torn final append is safe to discard: its record was never committed to the
            // index and the base device has not been written by overlay mode.
            if remainder != 0 {
                if !writable {
                    return Err(bad(format!(
                        "{} has an incomplete final record; open it in writable recovery mode to truncate the uncommitted tail",
                        path.display()
                    )));
                }
                file.set_len(HEADER + records * RECORD)?;
                file.sync_all()?;
            }
        }

        let full = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        Ok(OverlayDevice {
            name: format!("{} (changes kept in {})", base.name(), full.display()),
            base,
            path: full,
            length,
            identity,
            identity_hash,
            scheme,
            made_for,
            connected_as,
            resuming,
            writable,
            state: Mutex::new(State { file, index, records }),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn identity(&self) -> &str {
        &self.identity
    }

    /// What the changes file says about the drive it was made for, if it says anything.
    pub fn made_for(&self) -> Option<&str> {
        self.made_for.as_deref()
    }

    /// The same words for the drive it is used with now.
    pub fn connected_as(&self) -> &str {
        &self.connected_as
    }

    /// True when the file says it was made for a drive that is described differently from the
    /// one it is used with: the same drive on another port or adapter, a copy of it, or an image
    /// that was moved. The contents matched, so it is used all the same.
    pub fn connected_differently(&self) -> bool {
        match &self.made_for {
            Some(made_for) => !self.connected_as.is_empty() && *made_for != self.connected_as,
            None => false,
        }
    }

    pub fn changed_bytes(&self) -> u64 {
        self.lock().index.len() as u64 * CHUNK
    }

    pub fn changed_chunks(&self) -> Vec<u64> {
        let mut chunks: Vec<u64> = self.lock().index.keys().copied().collect();
        chunks.sort_unstable();
        chunks
    }

    pub fn changed_count(&self) -> usize {
        self.lock().index.len()
    }

    /// Checks every original block hash without writing anything. Call before creating a
    /// backup and again immediately before applying changes.
    pub fn verify_base(&self) -> io::Result<()> {
        let state = self.lock();
        let mut chunks: Vec<u64> = state.index.keys().copied().collect();
        chunks.sort_unstable();
        for chunk in chunks {
            let meta = state.index.get(&chunk).expect("chunk came from index");
            let current = read_chunk(self.base.as_ref(), chunk)?;
            if sha256(&current) != meta.original_hash {
                return Err(bad(format!(
                    "base device changed at chunk {chunk} (byte offset 0x{:X}); refusing to apply changes",
                    chunk * CHUNK
                )));
            }
        }
        Ok(())
    }

    /// Like `verify_base`, but a block that already is what the changes make it is fine: an
    /// attempt to apply them that was interrupted left some written, and the rest can still be.
    /// Anything else is refused. Says how many blocks are in each state.
    pub fn verify_base_for_apply(&self) -> io::Result<AppliedState> {
        let state = self.lock();
        let mut chunks: Vec<u64> = state.index.keys().copied().collect();
        chunks.sort_unstable();
        let mut counts = AppliedState {
            total: chunks.len(),
            ..AppliedState::default()
        };
        for chunk in chunks {
            let meta = state.index.get(&chunk).expect("chunk came from index");
            let (record_chunk, _, data) = read_record(&state.file, meta.at)?;
            if record_chunk != chunk {
                return Err(bad("changes file index does not match its record"));
            }
            match chunk_state(self.base.as_ref(), chunk, &meta.original_hash, &data)? {
                ChunkState::Untouched => counts.untouched += 1,
                ChunkState::Applied => counts.applied += 1,
                ChunkState::Other => {
                    return Err(bad(format!(
                        "base device changed at chunk {chunk} (byte offset 0x{:X}); refusing to apply changes",
                        chunk * CHUNK
                    )));
                }
            }
        }
        Ok(counts)
    }

    /// Applies the records to a writable base device. It performs a full validation pass before
    /// the first write, then rechecks each block immediately before writing it. A power loss or
    /// hardware failure can still interrupt the operation; keep the verified pre-apply backup.
    /// Applying again after an interruption goes on from where it stopped: a block that already is
    /// what the changes make it is skipped, and anything unexpected is still refused.
    pub fn apply_to(&self, target: &dyn BlockDevice) -> io::Result<u64> {
        if !target.can_write() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "target device is read-only",
            ));
        }
        // the sectors the target is addressed in don't matter, the changes are bytes
        if target.len() != self.length {
            return Err(bad(
                "target is not the same size as the device used to create this changes file",
            ));
        }
        // an interrupted attempt changed what is stored on it, which is why it was checked block
        // by block when this was opened
        if !self.resuming && device_identity_hash(target, &self.identity, self.scheme)? != self.identity_hash {
            return Err(bad(
                "target identity does not match the device used to create this changes file",
            ));
        }
        self.verify_base_for_apply()?;

        let state = self.lock();
        let mut chunks: Vec<u64> = state.index.keys().copied().collect();
        chunks.sort_unstable();
        let mut written = 0u64;
        let mut since_flush = 0u64;
        for chunk in chunks {
            let meta = state.index.get(&chunk).expect("chunk came from index");
            let (record_chunk, original_hash, data) = read_record(&state.file, meta.at)?;
            if record_chunk != chunk || original_hash != meta.original_hash {
                return Err(bad("changes file index does not match its record"));
            }
            let current = read_chunk(target, chunk)?;
            if sha256(&current) != original_hash {
                if current == data {
                    // written by an attempt that was interrupted, nothing to do for this block
                    continue;
                }
                return Err(bad(format!(
                    "target changed at chunk {chunk} after preflight; stopping before this block"
                )));
            }
            let start = chunk * CHUNK;
            let valid = (target.len() - start).min(CHUNK) as usize;
            target.write_at(start, &data[..valid])?;
            written += valid as u64;
            since_flush += valid as u64;
            if since_flush >= FLUSH_EVERY {
                target.flush()?;
                since_flush = 0;
            }
        }
        target.flush()?;
        Ok(written)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn store(&self, state: &mut State, chunk: u64, original_hash: [u8; 32], block: &[u8]) -> io::Result<()> {
        let data_hash = sha256(block);
        if let Some(meta) = state.index.get(&chunk).cloned() {
            // Write payload and its hash before the record checksum. A crash during this
            // update leaves an invalid checksum, never a silently mixed record.
            write_all_at(&state.file, block, meta.at + RECORD_PREFIX)?;
            write_all_at(&state.file, &data_hash, meta.at + 40)?;
            let checksum = record_hash(chunk, &meta.original_hash, &data_hash, block);
            write_all_at(&state.file, &checksum, meta.at + RECORD_HASH_OFFSET)?;
            return Ok(());
        }
        let at = HEADER + state.records * RECORD;
        let mut record = vec![0u8; RECORD as usize];
        record[..8].copy_from_slice(&chunk.to_le_bytes());
        record[8..40].copy_from_slice(&original_hash);
        record[40..72].copy_from_slice(&data_hash);
        let checksum = record_hash(chunk, &original_hash, &data_hash, block);
        record[72..104].copy_from_slice(&checksum);
        record[104..].copy_from_slice(block);
        write_all_at(&state.file, &record, at)?;
        state.index.insert(chunk, RecordMeta { at, original_hash });
        state.records += 1;
        Ok(())
    }
}

impl BlockDevice for OverlayDevice {
    fn name(&self) -> &str {
        &self.name
    }

    fn len(&self) -> u64 {
        self.length
    }

    fn sector_size(&self) -> u32 {
        self.base.sector_size()
    }

    fn can_write(&self) -> bool {
        self.writable
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        check_range(&self.name, self.length, offset, buf.len())?;
        if buf.is_empty() {
            return Ok(());
        }
        let state = self.lock();
        let end = offset + buf.len() as u64;
        let span = |from: u64, to: u64| (from - offset) as usize..(to - offset) as usize;

        let mut pending: Option<u64> = None;
        let mut pos = offset;
        while pos < end {
            let chunk = pos / CHUNK;
            let piece_end = ((chunk + 1) * CHUNK).min(end);
            match state.index.get(&chunk) {
                Some(meta) => {
                    if let Some(from) = pending.take() {
                        self.base.read_at(from, &mut buf[span(from, pos)])?;
                    }
                    let within = pos - chunk * CHUNK;
                    read_exact_at(
                        &state.file,
                        &mut buf[span(pos, piece_end)],
                        meta.at + RECORD_PREFIX + within,
                    )?;
                }
                None => {
                    pending.get_or_insert(pos);
                }
            }
            pos = piece_end;
        }
        if let Some(from) = pending {
            self.base.read_at(from, &mut buf[span(from, end)])?;
        }
        Ok(())
    }

    fn write_at(&self, offset: u64, data: &[u8]) -> io::Result<()> {
        if !self.writable {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "changes file was opened read-only",
            ));
        }
        check_range(&self.name, self.length, offset, data.len())?;
        if data.is_empty() {
            return Ok(());
        }
        let mut state = self.lock();
        let end = offset + data.len() as u64;
        let mut pos = offset;
        while pos < end {
            let chunk = pos / CHUNK;
            let chunk_start = chunk * CHUNK;
            let valid = (self.length - chunk_start).min(CHUNK);
            let piece_end = (chunk_start + CHUNK).min(end);
            let within = (pos - chunk_start) as usize;
            let count = (piece_end - pos) as usize;
            let source = &data[(pos - offset) as usize..(pos - offset) as usize + count];

            let (original_hash, mut block) = match state.index.get(&chunk) {
                Some(meta) => {
                    let mut block = vec![0u8; CHUNK as usize];
                    read_exact_at(&state.file, &mut block, meta.at + RECORD_PREFIX)?;
                    (meta.original_hash, block)
                }
                None => {
                    let mut block = read_chunk(self.base.as_ref(), chunk)?;
                    let original_hash = sha256(&block);
                    (original_hash, std::mem::take(&mut block))
                }
            };
            block[within..within + count].copy_from_slice(source);
            // The last chunk is zero padded in the change file and clipped when it is applied.
            debug_assert!(valid as usize <= block.len());
            self.store(&mut state, chunk, original_hash, &block)?;
            pos = piece_end;
        }
        Ok(())
    }

    fn flush(&self) -> io::Result<()> {
        if self.writable {
            self.lock().file.sync_data()
        } else {
            Ok(())
        }
    }

    fn drop_cache(&self) -> io::Result<bool> {
        let base = self.base.drop_cache()?;
        let state = self.lock();
        if self.writable {
            state.file.sync_data()?;
        }
        Ok(crate::device::drop_file_cache(&state.file)? && base)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::MemoryDevice;
    use crate::testing::{StrictSectors, drive_with_sectors, random_bytes};
    use std::io::Write;
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    struct Untouchable(Device);

    impl BlockDevice for Untouchable {
        fn name(&self) -> &str {
            "untouchable"
        }
        fn len(&self) -> u64 {
            self.0.len()
        }
        fn sector_size(&self) -> u32 {
            self.0.sector_size()
        }
        fn can_write(&self) -> bool {
            false
        }
        fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
            self.0.read_at(offset, buf)
        }
        fn write_at(&self, _offset: u64, _data: &[u8]) -> io::Result<()> {
            panic!("the drive underneath was written to");
        }
        fn flush(&self) -> io::Result<()> {
            Ok(())
        }
    }

    fn drive(length: u64, seed: u64) -> (Device, Vec<u8>) {
        let memory: Device = Arc::new(MemoryDevice::new(length));
        let data = random_bytes(length as usize, seed);
        memory.write_at(0, &data).unwrap();
        (Arc::new(Untouchable(memory)), data)
    }

    fn file() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("changes.fxdiff");
        (dir, path)
    }

    fn all(device: &dyn BlockDevice) -> Vec<u8> {
        let mut data = vec![0u8; device.len() as usize];
        device.read_at(0, &mut data).unwrap();
        data
    }

    /// Opens a changes file the way the versions before the sector size stopped counting made
    /// them: the sector size the drive had is hashed, and the places looked at sit at multiples
    /// of it. The only way left to get a file like theirs.
    fn open_as_before(base: &Device, path: &Path, key: &str) -> OverlayDevice {
        let scheme = Scheme::V2 {
            sector: base.sector_size(),
        };
        OverlayDevice::open_scheme(base.clone(), path, &DriveIdentity::plain(key), true, scheme).unwrap()
    }

    /// The same bytes on two drives, one addressed in `first`-byte sectors and one in `second`.
    #[allow(clippy::type_complexity)]
    fn two_views(
        length: u64,
        seed: u64,
        first: u32,
        second: u32,
    ) -> ((Device, Arc<StrictSectors>), (Device, Arc<StrictSectors>), Vec<u8>) {
        let bytes = random_bytes(length as usize, seed);
        let a = drive_with_sectors(length, first);
        let b = drive_with_sectors(length, second);
        a.0.write_at(0, &bytes).unwrap();
        b.0.write_at(0, &bytes).unwrap();
        (a, b, bytes)
    }

    /// Small writes that start and end wherever, how a file system changes a drive.
    fn change(overlay: &OverlayDevice, expected: &mut [u8]) {
        let end = expected.len() as u64;
        for (at, seed, count) in [
            (100u64, 1u64, 5usize),
            (4090, 2, 15),
            (70_000, 3, 9_000),
            (end - 7, 4, 7),
        ] {
            let data = random_bytes(count, seed);
            overlay.write_at(at, &data).unwrap();
            expected[at as usize..at as usize + count].copy_from_slice(&data);
        }
    }

    fn hex(hash: [u8; 32]) -> String {
        hash.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn an_untouched_overlay_reads_like_the_drive() {
        let (base, data) = drive(100_000, 7);
        let (_dir, path) = file();
        let overlay = OverlayDevice::open(base, &path).unwrap();
        assert_eq!(all(&overlay), data);
        assert_eq!(overlay.changed_count(), 0);
    }

    #[test]
    fn writes_only_change_the_overlay() {
        let (base, original) = drive(100_000, 7);
        let (_dir, path) = file();
        let overlay = OverlayDevice::open(base.clone(), &path).unwrap();
        let patch = random_bytes(10_000, 3);
        overlay.write_at(5_000, &patch).unwrap();
        let actual = all(&overlay);
        let mut expected = original.clone();
        expected[5_000..15_000].copy_from_slice(&patch);
        assert_eq!(actual, expected);
        assert_eq!(all(base.as_ref()), original);
        overlay.flush().unwrap();
    }

    #[test]
    fn changes_survive_reopen_and_keep_the_original_chunk_hash() {
        let (base, original) = drive(100_000, 7);
        let (_dir, path) = file();
        {
            let overlay = OverlayDevice::open(base.clone(), &path).unwrap();
            let patch = random_bytes(10_000, 3);
            overlay.write_at(5_000, &patch).unwrap();
            overlay.write_at(6_000, &random_bytes(1000, 5)).unwrap();
            overlay.flush().unwrap();
        }
        let again = OverlayDevice::open(base.clone(), &path).unwrap();
        assert_eq!(again.changed_count(), 3);
        again.verify_base().unwrap();
        let mut expected = original;
        expected[5_000..15_000].copy_from_slice(&random_bytes(10_000, 3));
        expected[6_000..7_000].copy_from_slice(&random_bytes(1000, 5));
        assert_eq!(all(&again), expected);
    }

    #[test]
    fn rejects_an_overlay_for_another_device_even_when_sizes_match() {
        let (base, _) = drive(100_000, 7);
        let (_dir, path) = file();
        OverlayDevice::open_with_identity(base, &path, "disk-serial-123").unwrap();

        let (other, _) = drive(100_000, 8);
        let err = OverlayDevice::open_with_identity(other, &path, "disk-serial-456")
            .err()
            .unwrap();
        assert!(err.to_string().contains("different drive/image"));
    }

    fn drive_named(key: &str, note: &str) -> DriveIdentity {
        DriveIdentity {
            key: key.into(),
            earlier: Vec::new(),
            note: note.into(),
        }
    }

    #[test]
    fn the_same_drive_connected_somewhere_else_still_fits() {
        let (base, _) = drive(100_000, 7);
        let (_dir, path) = file();
        let first = drive_named("physical-v2", "Disk sdb: Test (100 KB, USB), /dev/sdb");
        {
            let overlay = OverlayDevice::open_with_drive(base.clone(), &path, &first).unwrap();
            assert!(!overlay.connected_differently());
            overlay.write_at(2048, &[9; 100]).unwrap();
            overlay.flush().unwrap();
        }

        // it comes back as another disk, through another adapter: what is stored is the same
        let elsewhere = drive_named("physical-v2", "Disk sdc: Other name (100 KB, SATA), /dev/sdc");
        let overlay = OverlayDevice::open_read_only_with_drive(base.clone(), &path, &elsewhere).unwrap();
        assert_eq!(overlay.changed_count(), 1);
        assert_eq!(overlay.made_for(), Some("Disk sdb: Test (100 KB, USB), /dev/sdb"));
        assert_eq!(overlay.connected_as(), "Disk sdc: Other name (100 KB, SATA), /dev/sdc");
        assert!(overlay.connected_differently());
        overlay.verify_base().unwrap();

        // connected the way it was made, nothing to point out
        let overlay = OverlayDevice::open_read_only_with_drive(base, &path, &first).unwrap();
        assert!(!overlay.connected_differently());
    }

    #[test]
    fn a_different_drive_is_refused_even_when_it_is_called_the_same() {
        let (base, _) = drive(100_000, 7);
        let (_dir, path) = file();
        let same_name = drive_named("physical-v2", "Disk sdb");
        OverlayDevice::open_with_drive(base, &path, &same_name).unwrap();

        let (other, _) = drive(100_000, 8);
        let err = OverlayDevice::open_with_drive(other, &path, &same_name).err().unwrap();
        assert!(err.to_string().contains("different drive/image"), "{err}");

        // another size is told apart from another content
        let (smaller, _) = drive(50_000, 7);
        let err = OverlayDevice::open_with_drive(smaller, &path, &same_name)
            .err()
            .unwrap();
        assert!(err.to_string().contains("100000 bytes"), "{err}");
    }

    #[test]
    fn a_file_made_before_the_change_still_opens_and_applies() {
        let memory = Arc::new(MemoryDevice::new(32_768));
        let initial = random_bytes(32_768, 5);
        memory.write_at(0, &initial).unwrap();
        let readonly: Device = Arc::new(Untouchable(memory.clone()));
        let (_dir, path) = file();
        // an earlier version tied it to how the drive was connected
        let old_key = "physical-v1|id=sdb|path=/dev/sdb|model=Test|length=32768|sector=512|bus=USB";
        let patch = random_bytes(3000, 9);
        {
            let overlay = open_as_before(&readonly, &path, old_key);
            overlay.write_at(4096, &patch).unwrap();
            overlay.flush().unwrap();
        }

        let now = DriveIdentity {
            key: "physical-v2".into(),
            earlier: vec![old_key.to_string()],
            note: "Disk sdb: Test".into(),
        };
        let overlay = OverlayDevice::open_read_only_with_drive(readonly.clone(), &path, &now).unwrap();
        assert_eq!(overlay.changed_count(), 1);
        assert_eq!(overlay.identity(), old_key);
        // it never said anything about its drive, so there is nothing to compare
        assert_eq!(overlay.made_for(), None);
        assert!(!overlay.connected_differently());
        // applying checks the drive it is applied to with the identity it was made with, as the
        // command line tool does when it opens the changes without write access
        overlay.apply_to(memory.as_ref()).unwrap();
        let mut expected = initial;
        expected[4096..7096].copy_from_slice(&patch);
        assert_eq!(all(memory.as_ref()), expected);

        // connected another way than it was, an earlier file can't be told from another drive's
        let moved = DriveIdentity {
            key: "physical-v2".into(),
            earlier: vec!["physical-v1|id=sdc|path=/dev/sdc|model=Test|length=32768|sector=512|bus=USB".into()],
            note: "Disk sdc: Test".into(),
        };
        let (fresh, _) = drive(32_768, 5);
        assert!(OverlayDevice::open_read_only_with_drive(fresh, &path, &moved).is_err());
    }

    /// What the versions before this one worked out for a drive, taken from their own output.
    /// If it ever stops being the same, the changes files they made stop opening.
    #[test]
    fn the_identity_earlier_versions_made_is_still_worked_out_the_same_way() {
        let earlier = |device: &Device, key: &str| {
            let scheme = Scheme::V2 {
                sector: device.sector_size(),
            };
            hex(device_identity_hash(device.as_ref(), key, scheme).unwrap())
        };
        for (length, seed, key, want) in [
            (
                32_768u64,
                5u64,
                "physical-v2",
                "d9715ce83ffc854da23fea5c084886c7662d5fba2bd5526cad2b43f01dd123db",
            ),
            (
                100_000,
                21,
                "physical-v2",
                "300263f8d69f151dee7d9552f725d2a4ab71ec812adb4c821a1bbac44101e05d",
            ),
        ] {
            let memory: Device = Arc::new(MemoryDevice::new(length));
            memory.write_at(0, &random_bytes(length as usize, seed)).unwrap();
            assert_eq!(earlier(&memory, key), want, "{length} bytes, 512-byte sectors");
        }
        // the same bytes, as a drive with 4096-byte sectors and as one with 512-byte ones
        let (four_k, _) = drive_with_sectors(1 << 20, 4096);
        four_k.write_at(0, &random_bytes(1 << 20, 9)).unwrap();
        assert_eq!(
            earlier(&four_k, "four-k"),
            "4966bca4abc8751938d177839b66ed59e842a9381ad3cc313b1475c5aa67e5ce"
        );
        let (plain, _) = drive_with_sectors(1 << 20, 512);
        plain.write_at(0, &random_bytes(1 << 20, 9)).unwrap();
        assert_eq!(
            earlier(&plain, "four-k"),
            "3d79ac01e05044aadd08d63e42715903dcfa39ad432675bb4dab62f9600a075e"
        );
    }

    #[test]
    fn the_identity_of_a_drive_does_not_depend_on_the_sectors_it_is_addressed_in() {
        // lengths where a quarter of the drive isn't a multiple of 4096 are the ones that would
        // tell if the places looked at moved with the sectors
        for length in [1u64 << 20, 37 * 4096, 5 * 4096] {
            let ((four_k, _), (plain, _), _) = two_views(length, 9, 4096, 512);
            let on_four_k = device_identity_hash(four_k.as_ref(), "kind", Scheme::V3).unwrap();
            let on_plain = device_identity_hash(plain.as_ref(), "kind", Scheme::V3).unwrap();
            assert_eq!(hex(on_four_k), hex(on_plain), "{length} bytes");
            for (position, _) in read_samples(plain.as_ref(), SAMPLE_ALIGN).unwrap().parts {
                assert_eq!(
                    position % 4096,
                    0,
                    "{length} bytes: a place looked at isn't a multiple of 4096"
                );
            }
            // what earlier versions made did depend on them, so they are read with the sector
            // size their header keeps
            let before = |device: &Device, sector| {
                hex(device_identity_hash(device.as_ref(), "kind", Scheme::V2 { sector }).unwrap())
            };
            assert_ne!(before(&four_k, 4096), before(&plain, 512), "{length} bytes");
        }
    }

    #[test]
    fn changes_kept_through_one_adapter_fit_the_same_drive_through_another() {
        for (made_with, used_with) in [(512u32, 4096u32), (4096, 512)] {
            let ((made, _), (used, used_strict), bytes) = two_views(1 << 20, 31, made_with, used_with);
            let (_dir, path) = file();
            let mut expected = bytes.clone();
            {
                let overlay = OverlayDevice::open_with_identity(made.clone(), &path, "console").unwrap();
                change(&overlay, &mut expected);
                overlay.flush().unwrap();
            }
            // the header says what the drive was addressed in, for people to read
            let raw = std::fs::read(&path).unwrap();
            assert_eq!(u32::from_le_bytes(raw[16..20].try_into().unwrap()), made_with);

            let overlay = OverlayDevice::open_read_only_with_identity(used.clone(), &path, "console").unwrap();
            assert_eq!(overlay.sector_size(), used_with);
            assert_eq!(overlay.identity(), "console");
            assert!(all(&overlay) == expected, "{made_with} then {used_with}");
            overlay.apply_to(used.as_ref()).unwrap();
            assert!(all(used.as_ref()) == expected, "{made_with} then {used_with}");
            assert_eq!(used_strict.misaligned.load(Ordering::SeqCst), 0);
            // the drive it was made on wasn't written to
            assert!(all(made.as_ref()) == bytes);
        }
    }

    #[test]
    fn another_drive_is_still_refused_through_any_adapter() {
        let ((made, _), (_, _), bytes) = two_views(1 << 20, 31, 512, 4096);
        let (_dir, path) = file();
        {
            let overlay = OverlayDevice::open_with_identity(made.clone(), &path, "console").unwrap();
            overlay.write_at(100, b"changed").unwrap();
            overlay.flush().unwrap();
        }
        for sector in [512u32, 4096] {
            // other bytes, where the drive is looked at
            let (other, _) = drive_with_sectors(1 << 20, sector);
            other.write_at(0, &random_bytes(1 << 20, 32)).unwrap();
            let err = OverlayDevice::open_read_only_with_identity(other, &path, "console")
                .err()
                .unwrap();
            assert!(err.to_string().contains("doesn't fit"), "{sector}: {err}");

            // the same bytes but another kind of drive
            let (same, _) = drive_with_sectors(1 << 20, sector);
            same.write_at(0, &bytes).unwrap();
            assert!(OverlayDevice::open_read_only_with_identity(same, &path, "another kind").is_err());

            // the same start but not the same size
            let (longer, _) = drive_with_sectors(2 << 20, sector);
            longer.write_at(0, &bytes).unwrap();
            let err = OverlayDevice::open_read_only_with_identity(longer, &path, "console")
                .err()
                .unwrap();
            assert!(err.to_string().contains("bytes"), "{sector}: {err}");
        }
    }

    #[test]
    fn a_file_made_by_an_earlier_version_fits_the_same_drive_through_another_adapter() {
        for (made_with, used_with) in [(512u32, 4096u32), (4096, 512)] {
            let ((made, _), (used, used_strict), bytes) = two_views(1 << 20, 41, made_with, used_with);
            let (_dir, path) = file();
            let mut expected = bytes.clone();
            {
                let overlay = open_as_before(&made, &path, "console");
                change(&overlay, &mut expected);
                overlay.flush().unwrap();
            }
            let overlay = OverlayDevice::open_read_only_with_identity(used.clone(), &path, "console").unwrap();
            assert_eq!(overlay.identity(), "console");
            overlay.apply_to(used.as_ref()).unwrap();
            assert!(all(used.as_ref()) == expected, "{made_with} then {used_with}");
            assert_eq!(used_strict.misaligned.load(Ordering::SeqCst), 0);

            // and it still tells another drive apart, through either adapter
            for sector in [512u32, 4096] {
                let (other, _) = drive_with_sectors(1 << 20, sector);
                other.write_at(0, &random_bytes(1 << 20, 42)).unwrap();
                assert!(OverlayDevice::open_read_only_with_identity(other, &path, "console").is_err());
            }
        }
    }

    /// A drive that stops accepting writes after a few, as when the power goes.
    struct PowerCut {
        inner: Arc<MemoryDevice>,
        writes_left: std::sync::atomic::AtomicIsize,
    }

    impl PowerCut {
        fn new(inner: Arc<MemoryDevice>, writes_left: isize) -> PowerCut {
            PowerCut {
                inner,
                writes_left: std::sync::atomic::AtomicIsize::new(writes_left),
            }
        }
    }

    impl BlockDevice for PowerCut {
        fn name(&self) -> &str {
            "power-cut"
        }
        fn len(&self) -> u64 {
            self.inner.len()
        }
        fn can_write(&self) -> bool {
            true
        }
        fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
            self.inner.read_at(offset, buf)
        }
        fn write_at(&self, offset: u64, data: &[u8]) -> io::Result<()> {
            if self.writes_left.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) <= 0 {
                return Err(io::Error::other("the power went"));
            }
            self.inner.write_at(offset, data)
        }
        fn flush(&self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A drive with changes kept for it in several blocks spread over it, and the file they are in.
    fn drive_with_changes() -> (Arc<MemoryDevice>, Device, tempfile::TempDir, PathBuf, Vec<u8>) {
        let memory = Arc::new(MemoryDevice::new(100_000));
        let initial = random_bytes(100_000, 21);
        memory.write_at(0, &initial).unwrap();
        let readonly: Device = Arc::new(Untouchable(memory.clone()));
        let (dir, path) = file();
        let mut expected = initial;
        {
            let overlay =
                OverlayDevice::open_with_drive(readonly.clone(), &path, &drive_named("physical-v2", "Disk")).unwrap();
            // the first block is in the first 64 KiB, which is looked at to tell drives apart
            for (at, seed) in [(100u64, 1u64), (9_000, 2), (30_000, 3), (70_000, 4)] {
                let patch = random_bytes(500, seed);
                overlay.write_at(at, &patch).unwrap();
                expected[at as usize..at as usize + 500].copy_from_slice(&patch);
            }
            overlay.flush().unwrap();
        }
        (memory, readonly, dir, path, expected)
    }

    #[test]
    fn an_interrupted_apply_goes_on_from_where_it_stopped() {
        let (memory, readonly, _dir, path, expected) = drive_with_changes();
        let identity = drive_named("physical-v2", "Disk");
        let before = all(memory.as_ref());

        // the power goes after two blocks
        let cut = PowerCut::new(memory.clone(), 2);
        let overlay = OverlayDevice::open_read_only_with_drive(readonly.clone(), &path, &identity).unwrap();
        assert!(overlay.apply_to(&cut).is_err());
        let half = all(memory.as_ref());
        assert_ne!(half, before);
        assert_ne!(half, expected);

        // the drive isn't what the file was made for any more, but it is told it was half way,
        // and not another drive
        let overlay = OverlayDevice::open_read_only_with_drive(readonly.clone(), &path, &identity).unwrap();
        let state = overlay.verify_base_for_apply().unwrap();
        assert!(state.is_partly_applied() && !state.is_fully_applied());
        assert_eq!((state.total, state.applied, state.untouched, state.other), (4, 2, 2, 0));
        // the strict check still says the drive isn't as it was
        assert!(overlay.verify_base().is_err());
        // reads show the changes, as they will be
        assert_eq!(all(&overlay), expected);

        // applying again writes only what is left, and the result is the same as in one go
        let written = overlay.apply_to(memory.as_ref()).unwrap();
        assert_eq!(written, 2 * 4096);
        assert_eq!(all(memory.as_ref()), expected);

        // and it is known to be applied now: it says so instead of calling it another drive
        let err = OverlayDevice::open_read_only_with_drive(readonly, &path, &identity)
            .err()
            .unwrap();
        assert!(err.to_string().contains("already applied"), "{err}");
        // applying it a second time to the same blocks would change nothing
        assert_eq!(overlay.apply_to(memory.as_ref()).unwrap(), 0);
        assert_eq!(all(memory.as_ref()), expected);
    }

    #[test]
    fn applying_again_when_the_places_looked_at_were_not_touched_writes_nothing_more() {
        // the changes are all far from the places that tell drives apart, so the file still fits
        // the drive after they were applied and it goes on being usable
        let memory = Arc::new(MemoryDevice::new(400_000));
        let initial = random_bytes(400_000, 33);
        memory.write_at(0, &initial).unwrap();
        let readonly: Device = Arc::new(Untouchable(memory.clone()));
        let (_dir, path) = file();
        let identity = drive_named("physical-v2", "Disk");
        {
            let overlay = OverlayDevice::open_with_drive(readonly.clone(), &path, &identity).unwrap();
            overlay.write_at(150_000, &[3; 100]).unwrap();
            overlay.flush().unwrap();
        }
        let overlay = OverlayDevice::open_read_only_with_drive(readonly.clone(), &path, &identity).unwrap();
        assert_eq!(overlay.apply_to(memory.as_ref()).unwrap(), 4096);
        let again = OverlayDevice::open_read_only_with_drive(readonly, &path, &identity);
        // whichever way it goes, it is never written a second time
        match again {
            Ok(again) => {
                assert!(again.verify_base_for_apply().unwrap().is_fully_applied());
                assert_eq!(again.apply_to(memory.as_ref()).unwrap(), 0);
            }
            Err(err) => assert!(err.to_string().contains("already applied"), "{err}"),
        }
    }

    #[test]
    fn an_interrupted_apply_cannot_be_added_to_before_it_is_finished() {
        let (memory, readonly, _dir, path, _) = drive_with_changes();
        let identity = drive_named("physical-v2", "Disk");
        let cut = PowerCut::new(memory.clone(), 2);
        OverlayDevice::open_read_only_with_drive(readonly.clone(), &path, &identity)
            .unwrap()
            .apply_to(&cut)
            .unwrap_err();
        let err = OverlayDevice::open_with_drive(readonly, &path, &identity)
            .err()
            .unwrap();
        assert!(
            err.to_string().contains("partly applied") && err.to_string().contains("2 of 4"),
            "{err}"
        );
    }

    #[test]
    fn changes_that_were_applied_are_recognised_as_applied() {
        let (memory, readonly, _dir, path, expected) = drive_with_changes();
        let identity = drive_named("physical-v2", "Disk");
        OverlayDevice::open_read_only_with_drive(readonly.clone(), &path, &identity)
            .unwrap()
            .apply_to(memory.as_ref())
            .unwrap();
        assert_eq!(all(memory.as_ref()), expected);

        // what is stored at the places looked at changed, so it doesn't fit as it did, and it says why
        let err = OverlayDevice::open_read_only_with_drive(readonly, &path, &identity)
            .err()
            .unwrap();
        assert!(err.to_string().contains("already applied"), "{err}");
        assert!(!err.to_string().contains("different drive"), "{err}");
    }

    #[test]
    fn a_drive_changed_some_other_way_is_still_refused_after_a_cut() {
        let (memory, readonly, _dir, path, _) = drive_with_changes();
        let identity = drive_named("physical-v2", "Disk");
        let cut = PowerCut::new(memory.clone(), 2);
        OverlayDevice::open_read_only_with_drive(readonly.clone(), &path, &identity)
            .unwrap()
            .apply_to(&cut)
            .unwrap_err();
        // and then something else wrote to a block that was still waiting
        memory.write_at(70_100, &[0xEE; 40]).unwrap();
        let err = OverlayDevice::open_read_only_with_drive(readonly, &path, &identity)
            .err()
            .unwrap();
        assert!(err.to_string().contains("different drive/image"), "{err}");
    }

    #[test]
    fn a_blank_drive_is_not_taken_for_one_that_was_half_way() {
        // changes kept for a drive full of zeros: another blank drive matches every block as it
        // was, but none is as the changes make it, so there is no half way to go on from
        let memory = Arc::new(MemoryDevice::new(100_000));
        let readonly: Device = Arc::new(Untouchable(memory.clone()));
        let (_dir, path) = file();
        let identity = drive_named("physical-v2", "Disk");
        {
            let overlay = OverlayDevice::open_with_drive(readonly.clone(), &path, &identity).unwrap();
            overlay.write_at(100, &[5; 300]).unwrap();
            overlay.flush().unwrap();
        }
        let other = Arc::new(MemoryDevice::new(100_000));
        other.write_at(50_000, &[1; 300]).unwrap(); // another drive, which differs somewhere
        let other: Device = Arc::new(Untouchable(other));
        let err = OverlayDevice::open_read_only_with_drive(other, &path, &identity)
            .err()
            .unwrap();
        assert!(err.to_string().contains("different drive/image"), "{err}");
    }

    #[test]
    fn a_damaged_note_is_left_out_and_the_changes_still_open() {
        let (base, _) = drive(100_000, 7);
        let (_dir, path) = file();
        let identity = drive_named("physical-v2", "Disk sdb: Test");
        OverlayDevice::open_with_drive(base.clone(), &path, &identity).unwrap();
        let overlay = OverlayDevice::open_read_only_with_drive(base.clone(), &path, &identity);
        // nothing was written, so it has no records: read-only opening still works
        assert_eq!(overlay.err().map(|e| e.to_string()), None);

        let mut bytes = std::fs::read(&path).unwrap();
        assert_eq!(read_note(&bytes).as_deref(), Some("Disk sdb: Test"));
        bytes[NOTE_AT + 3] ^= 0xFF;
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(read_note(&bytes), None);
        let overlay = OverlayDevice::open_read_only_with_drive(base, &path, &identity).unwrap();
        assert_eq!(overlay.made_for(), None);
    }

    #[test]
    fn a_note_is_kept_to_one_short_line() {
        assert_eq!(tidy_note("  two\nlines\tand a tab  "), "two lines and a tab");
        assert_eq!(tidy_note(&"x".repeat(5000)).len(), NOTE_MAX);
        let long = header([0; 32], 1, 512, &"é".repeat(2000));
        assert!(read_note(&long).is_some());
        assert_eq!(read_note(&header([0; 32], 1, 512, "")), None);
    }

    #[test]
    fn refuses_a_base_changed_after_the_overlay_was_created() {
        let memory = Arc::new(MemoryDevice::new(32_768));
        memory.write_at(0, &random_bytes(32_768, 11)).unwrap();
        let base: Device = memory.clone();
        let (_dir, path) = file();
        let overlay = OverlayDevice::open(base, &path).unwrap();
        overlay.write_at(0, &[1, 2, 3, 4]).unwrap();

        memory.write_at(0, &[9, 9, 9, 9]).unwrap();
        assert!(overlay.verify_base().is_err());
    }

    #[test]
    fn apply_requires_a_writable_target_and_writes_only_after_preflight() {
        let memory = Arc::new(MemoryDevice::new(32_768));
        let initial = random_bytes(32_768, 77);
        memory.write_at(0, &initial).unwrap();
        let readonly: Device = Arc::new(Untouchable(memory.clone()));
        let (_dir, path) = file();
        let overlay = OverlayDevice::open(readonly, &path).unwrap();
        let patch = random_bytes(5000, 8);
        overlay.write_at(2048, &patch).unwrap();
        assert!(overlay.apply_to(memory.as_ref()).is_ok());
        let mut expected = initial;
        expected[2048..7048].copy_from_slice(&patch);
        assert_eq!(all(memory.as_ref()), expected);
    }

    #[test]
    fn read_only_open_does_not_repair_a_torn_tail_or_allow_writes() {
        let (base, _) = drive(32_768, 8);
        let (_dir, path) = file();
        {
            let overlay = OverlayDevice::open_with_identity(base.clone(), &path, "disk-8").unwrap();
            overlay.write_at(0, &[1, 2, 3]).unwrap();
            overlay.flush().unwrap();
        }
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(b"partial-record").unwrap();
        file.sync_all().unwrap();
        let before = std::fs::metadata(&path).unwrap().len();

        let err = OverlayDevice::open_read_only_with_identity(base.clone(), &path, "disk-8")
            .err()
            .unwrap();
        assert!(err.to_string().contains("incomplete final record"));
        assert_eq!(
            std::fs::metadata(&path).unwrap().len(),
            before,
            "read-only inspection changed the file"
        );

        let recovered = OverlayDevice::open_with_identity(base, &path, "disk-8").unwrap();
        assert!(recovered.can_write());
        assert_eq!(std::fs::metadata(&path).unwrap().len(), HEADER + RECORD);
        let recovered_base = recovered.base.clone();
        drop(recovered);
        let read_only = OverlayDevice::open_read_only_with_identity(recovered_base, &path, "disk-8").unwrap();
        assert!(!read_only.can_write());
        assert!(read_only.write_at(0, &[9]).is_err());
    }

    #[test]
    fn damaged_record_payload_is_rejected() {
        let (base, _) = drive(32_768, 2);
        let (_dir, path) = file();
        {
            let overlay = OverlayDevice::open(base.clone(), &path).unwrap();
            overlay.write_at(0, &[1, 2, 3]).unwrap();
        }
        let file = OpenOptions::new().read(true).write(true).open(&path).unwrap();
        let mut byte = [0u8; 1];
        read_exact_at(&file, &mut byte, HEADER + RECORD_PREFIX).unwrap();
        byte[0] ^= 0xFF;
        write_all_at(&file, &byte, HEADER + RECORD_PREFIX).unwrap();
        assert!(OverlayDevice::open(base, &path).is_err());
    }

    #[test]
    fn damaged_record_metadata_is_rejected() {
        let (base, _) = drive(32_768, 2);
        let (_dir, path) = file();
        {
            let overlay = OverlayDevice::open(base.clone(), &path).unwrap();
            overlay.write_at(0, &[1, 2, 3]).unwrap();
        }
        let file = OpenOptions::new().read(true).write(true).open(&path).unwrap();
        let mut byte = [0u8; 1];
        read_exact_at(&file, &mut byte, HEADER + 8).unwrap();
        byte[0] ^= 0x01;
        write_all_at(&file, &byte, HEADER + 8).unwrap();
        let err = OverlayDevice::open(base, &path).err().unwrap();
        assert!(err.to_string().contains("damaged record metadata"));
    }

    #[test]
    fn a_legacy_overlay_is_rejected_instead_of_being_treated_as_safe_to_apply() {
        let (base, _) = drive(32_768, 2);
        let (_dir, path) = file();
        let mut legacy = vec![0u8; HEADER as usize];
        legacy[..8].copy_from_slice(LEGACY_MAGIC);
        std::fs::write(&path, legacy).unwrap();
        let err = OverlayDevice::open(base, &path).err().unwrap();
        assert!(err.to_string().contains("legacy FXDIFF01"));
    }
}
