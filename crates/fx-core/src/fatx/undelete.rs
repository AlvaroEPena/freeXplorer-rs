//! Finding files that were deleted, and what was in them.
//!
//! Deleting a file only changes one byte of its entry in the directory, the one with the length
//! of the name. The name, the first cluster, the size and the dates stay where they were. What
//! doesn't stay is the chain of clusters, because the FAT entries of the file are made free. So
//! the clusters a deleted file had have to be guessed, and that is what this does, the way
//! `fatx` does it: from the first cluster on, the clusters that are free are taken, in order,
//! and the ones that aren't are skipped, until there are as many as the size needs.
//!
//! Nothing here is certain, and nothing here writes to the volume. What the guess is worth is
//! said for each file:
//!
//! - **Intact**: its clusters are all free and one after the other from the first one. If it was
//!   written like that and nothing wrote over it since, it is as it was.
//! - **Scattered**: clusters that are in use had to be skipped to find enough, or a chain of leaked
//!   clusters was taken in. The file may have been in pieces, or it may be partly written over.
//! - **Contested**: another deleted file's guess has some of the same clusters. One of the two
//!   wrote over the other, or one of the guesses is wrong, and there's no telling which. Both can
//!   still be read, and neither is called intact.
//! - **Lost**: the first cluster is in use again, or there aren't enough free ones. There's nothing
//!   to read.
//!
//! Every file is guessed on its own, without looking at the others, and only then are the guesses
//! compared. Taking clusters away from one file to give them to another, as `fatx` does when the
//! second is newer, can take them from a file that was never touched, and that one would then
//! be lost for no reason. Keeping both guesses only costs that one of them is partly wrong, and
//! it says so.

use std::collections::{HashMap, HashSet};
use std::io::Write;

use chrono::NaiveDateTime;

use super::name::{self, MAX_LENGTH};
use super::time;
use super::volume::{ENTRY_SIZE, FatxVolume};
use crate::error::{Error, ErrorKind, Result};

/// More than this is a volume that isn't one, or one that is all garbage.
const MOST_CANDIDATES: usize = 200_000;

/// How deep a deleted folder can be inside a deleted folder before it's taken for garbage.
const MOST_DEPTH: usize = 64;

/// What to do while looking.
#[derive(Debug, Clone, Copy)]
pub struct FindOptions {
    /// Let a file take in a chain of clusters that belong to nothing, if it begins where the file
    /// is looking and fits in what it still needs.
    pub adopt_leaked_chains: bool,
}

impl Default for FindOptions {
    fn default() -> Self {
        FindOptions {
            adopt_leaked_chains: true,
        }
    }
}

/// How far to trust what a guess for a deleted file says it was made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Recoverability {
    Intact,
    Scattered,
    Contested,
    Lost,
}

impl Recoverability {
    pub fn name(self) -> &'static str {
        match self {
            Recoverability::Intact => "intact",
            Recoverability::Scattered => "scattered",
            Recoverability::Contested => "contested",
            Recoverability::Lost => "lost",
        }
    }

    /// Whether there are clusters to read.
    pub fn can_be_read(self) -> bool {
        self != Recoverability::Lost
    }
}

/// A file or folder that was deleted.
#[derive(Debug, Clone)]
pub struct DeletedEntry {
    pub path: String,
    pub name: String,
    pub is_folder: bool,
    pub size: u64,
    pub first_cluster: u32,
    pub modified: NaiveDateTime,
    /// The folder it was in was deleted too.
    pub in_deleted_folder: bool,
    pub chances: Recoverability,
    /// Why it isn't intact, or why it is lost. Empty for one that is intact.
    pub why: String,
    /// The clusters it is believed to have had, in order. Empty for a file with nothing in it, for
    /// a folder, and for what is lost.
    pub clusters: Vec<u32>,
}

/// What was found.
#[derive(Debug, Default)]
pub struct Deleted {
    pub entries: Vec<DeletedEntry>,
    /// Things that make what is found less certain, or that couldn't be looked at.
    pub notes: Vec<String>,
}

/// A deleted entry, before its clusters are guessed.
struct Candidate {
    path: String,
    name: String,
    is_folder: bool,
    size: u64,
    first_cluster: u32,
    modified: NaiveDateTime,
    in_deleted_folder: bool,
}

struct Guess {
    chances: Recoverability,
    why: String,
    clusters: Vec<u32>,
}

/// What a guess for one file is made of, before the guesses are compared.
struct Solo {
    clusters: Vec<u32>,
    skipped: u64,
    adopted: bool,
    /// Why there is nothing to read, if there isn't.
    lost: Option<&'static str>,
}

fn has(set: &[u64], c: u32) -> bool {
    set.get((c >> 6) as usize)
        .is_some_and(|word| word & (1u64 << (c & 63)) != 0)
}

fn put(set: &mut [u64], c: u32) {
    set[(c >> 6) as usize] |= 1u64 << (c & 63);
}

/// The end of the entries in a directory: the first two bytes are both 0xFF or both 0.
fn is_end(raw: &[u8]) -> bool {
    (raw[0] == 0xFF && raw[1] == 0xFF) || (raw[0] == 0 && raw[1] == 0)
}

fn child_path(parent: &str, name: &str) -> String {
    if parent == "\\" {
        format!("\\{name}")
    } else {
        format!("{parent}\\{name}")
    }
}

impl FatxVolume {
    /// Looks for deleted files and folders and guesses what they were made of. It only reads.
    /// Like `check`, it re-reads every directory, so handles handed out before are stale after.
    pub fn find_deleted(&mut self, options: FindOptions) -> Result<Deleted> {
        let count = self.geometry.cluster_count;
        let cluster_size = self.geometry.cluster_size as usize;
        let mut notes = Vec::new();

        let analysis = self.analyse(&mut |_| {})?;
        if analysis.report.errors() > 0 {
            notes.push(
                "the volume has errors, so which clusters are free isn't certain. Run fsck first if you can".into(),
            );
        }
        let (leaked, _) = self.orphan_bitmap(&analysis.owned)?;
        let chains = if options.adopt_leaked_chains {
            self.lost_chains(&leaked)?
        } else {
            HashMap::new()
        };

        let mut used = vec![0u64; (count as usize + 64) / 64];
        for c in 1..=count {
            if self.fat.get(c)? != 0 {
                put(&mut used, c);
            }
        }

        // the entries that are deleted, in the folders that are there
        let mut candidates: Vec<Candidate> = Vec::new();
        let mut live: HashSet<(u32, u64)> = HashSet::new();
        let mut buffer = vec![0u8; cluster_size];
        let mut stack = vec![(self.root, "\\".to_string())];
        // A folder whose entry points at the cluster of one that has been looked at is the same
        // folder again. Following it would go on for ever, which a damaged volume can have.
        let mut looked_at: HashSet<u32> = HashSet::new();
        while let Some((dir, dir_path)) = stack.pop() {
            let first = self.nodes[dir.0].first_cluster;
            if !looked_at.insert(first) {
                notes.push(format!(
                    "{dir_path} is the same folder as one that was already looked at, so it was skipped"
                ));
                continue;
            }
            let kids = match self.child_ids(dir) {
                Ok(kids) => kids,
                Err(Error::Fatx { .. }) => {
                    notes.push(format!(
                        "{dir_path} couldn't be read, what was deleted in it isn't listed"
                    ));
                    continue;
                }
                Err(other) => return Err(other),
            };
            for kid in kids {
                let node = &self.nodes[kid.0];
                live.insert((node.first_cluster, node.size));
                if node.is_directory() {
                    stack.push((kid, self.path_of(kid)));
                }
            }
            let mut ended = false;
            for cluster in self.listing(dir).clusters.clone() {
                self.device
                    .read_at(self.geometry.cluster_offset(cluster), &mut buffer)?;
                for raw in buffer.as_chunks::<ENTRY_SIZE>().0.iter() {
                    if is_end(raw) {
                        ended = true;
                        continue;
                    }
                    // before the end, an entry with a real length for its name is one that is there. One
                    // without, which is what 0xE5 is, and what is left when the end was moved back over
                    // it, was deleted. So is anything after the end.
                    if (1..=MAX_LENGTH).contains(&(raw[0] as usize)) && !ended {
                        continue;
                    }
                    if let Some(found) = self.candidate_from(raw, &dir_path, false) {
                        candidates.push(found);
                    }
                }
            }
            if candidates.len() > MOST_CANDIDATES {
                notes.push("there are too many deleted entries to go through, the rest weren't looked at".into());
                break;
            }
        }

        // the entries inside the folders that were deleted, if what was in their cluster is still there
        let mut opened: HashSet<u32> = HashSet::new();
        let mut index = 0;
        while index < candidates.len() && candidates.len() <= MOST_CANDIDATES {
            let (is_folder, first, path) = {
                let c = &candidates[index];
                (c.is_folder, c.first_cluster, c.path.clone())
            };
            index += 1;
            if !is_folder
                || !(1..=count).contains(&first)
                || has(&used, first)
                || path.matches('\\').count() > MOST_DEPTH
                || !opened.insert(first)
            {
                continue;
            }
            self.device.read_at(self.geometry.cluster_offset(first), &mut buffer)?;
            for raw in buffer.as_chunks::<ENTRY_SIZE>().0.iter() {
                if is_end(raw) {
                    continue;
                }
                if let Some(found) = self.candidate_from(raw, &path, true) {
                    candidates.push(found);
                }
            }
        }

        // an entry that was moved or renamed leaves the old one behind, for a file that is still there
        let before = candidates.len();
        candidates.retain(|c| c.first_cluster == 0 || !live.contains(&(c.first_cluster, c.size)));
        let mut seen = HashSet::new();
        candidates.retain(|c| seen.insert((c.path.clone(), c.first_cluster, c.size)));
        let stale = before - candidates.len();
        if stale > 0 {
            notes.push(format!(
                "{stale} deleted entries were left out, they are copies of files that were moved or renamed and are still there"
            ));
        }

        // each one on its own, and then the guesses side by side
        let solos: Vec<Solo> = candidates.iter().map(|c| self.guess_alone(c, &used, &chains)).collect();
        let mut wanted_by: HashMap<u32, Vec<usize>> = HashMap::new();
        for (i, solo) in solos.iter().enumerate() {
            for &c in &solo.clusters {
                wanted_by.entry(c).or_default().push(i);
            }
        }
        let guesses: Vec<Guess> = solos
            .into_iter()
            .enumerate()
            .map(|(i, solo)| label(i, solo, &candidates, &wanted_by))
            .collect();

        // What was in a folder that is lost can't be believed
        let lost_folders: HashSet<String> = candidates
            .iter()
            .zip(&guesses)
            .filter(|(c, g)| c.is_folder && g.chances == Recoverability::Lost)
            .map(|(c, _)| format!("{}\\", c.path))
            .collect();
        let mut entries = Vec::new();
        let mut dropped = 0;
        for (candidate, guess) in candidates.into_iter().zip(guesses) {
            let prefix = format!("{}\\", candidate.path);
            if candidate.in_deleted_folder && lost_folders.iter().any(|lost| prefix.starts_with(lost)) {
                dropped += 1;
                continue;
            }
            entries.push(DeletedEntry {
                path: candidate.path,
                name: candidate.name,
                is_folder: candidate.is_folder,
                size: candidate.size,
                first_cluster: candidate.first_cluster,
                modified: candidate.modified,
                in_deleted_folder: candidate.in_deleted_folder,
                chances: guess.chances,
                why: guess.why,
                clusters: guess.clusters,
            });
        }
        if dropped > 0 {
            notes.push(format!(
                "{dropped} entries that were in folders that can't be read any more were left out"
            ));
        }
        entries.sort_by(|a, b| {
            a.path
                .to_lowercase()
                .cmp(&b.path.to_lowercase())
                .then_with(|| b.modified.cmp(&a.modified))
        });
        Ok(Deleted { entries, notes })
    }

    /// Writes what a deleted file held to `out`, from the clusters it was guessed to have had.
    /// It only reads the volume.
    pub fn read_deleted(&self, entry: &DeletedEntry, out: &mut dyn Write) -> Result<u64> {
        if entry.is_folder || !entry.chances.can_be_read() {
            return Err(Error::fatx(
                ErrorKind::InvalidOperation,
                format!("{} has nothing that can be read", entry.path),
            ));
        }
        let cluster_size = self.geometry.cluster_size as u64;
        let mut buffer = vec![0u8; cluster_size as usize];
        let mut left = entry.size;
        for &cluster in &entry.clusters {
            if left == 0 {
                break;
            }
            self.device
                .read_at(self.geometry.cluster_offset(cluster), &mut buffer)?;
            let count = left.min(cluster_size) as usize;
            out.write_all(&buffer[..count])?;
            left -= count as u64;
        }
        Ok(entry.size - left)
    }

    /// An entry that is deleted and could be a real one, from the 64 bytes it is in.
    fn candidate_from(&self, raw: &[u8], parent: &str, in_deleted_folder: bool) -> Option<Candidate> {
        let marked = raw[0] as usize;
        // a name that has its length is read with it, and one that was deleted has to be read to where it ends
        let name_length = if (1..=MAX_LENGTH).contains(&marked) {
            marked
        } else {
            raw[2..2 + MAX_LENGTH]
                .iter()
                .position(|&b| b == 0 || b == 0xFF)
                .unwrap_or(MAX_LENGTH)
        };
        if name_length == 0 {
            return None;
        }
        let node = self.parse_entry(raw, name_length);
        if !name::is_valid(&node.name) {
            return None;
        }
        let is_folder = node.is_directory();
        let in_volume = (1..=self.geometry.cluster_count).contains(&node.first_cluster);
        // a folder, or a file that has something in it, has to start somewhere on the volume, and one
        // with nothing in it may not have a cluster at all
        let fits = if is_folder || node.size > 0 {
            in_volume
        } else {
            node.first_cluster == 0 || in_volume
        };
        if !fits {
            return None;
        }
        Some(Candidate {
            path: child_path(parent, &node.name),
            name: node.name.clone(),
            is_folder,
            size: node.size,
            first_cluster: node.first_cluster,
            modified: time::decode(node.modified, self.flavor),
            in_deleted_folder,
        })
    }

    /// The chains that belong to nothing, by the cluster they start at.
    fn lost_chains(&mut self, leaked: &[u64]) -> Result<HashMap<u32, Vec<u32>>> {
        let mut chains = HashMap::new();
        for piece in self.leaked_pieces(leaked, u64::MAX)? {
            let mut clusters = Vec::with_capacity(piece.length as usize);
            let mut c = piece.first;
            for _ in 0..piece.length {
                clusters.push(c);
                c = self.fat.get(c)?;
            }
            chains.insert(piece.first, clusters);
        }
        Ok(chains)
    }

    /// What clusters a deleted entry had, as far as can be told from the volume alone, without
    /// looking at what the other deleted entries had.
    fn guess_alone(&self, candidate: &Candidate, used: &[u64], chains: &HashMap<u32, Vec<u32>>) -> Solo {
        let count = self.geometry.cluster_count;
        let cluster_size = self.geometry.cluster_size as u64;
        let nothing = |lost: Option<&'static str>| Solo {
            clusters: Vec::new(),
            skipped: 0,
            adopted: false,
            lost,
        };

        if !candidate.is_folder && candidate.size == 0 {
            return nothing(None);
        }
        let needed = if candidate.is_folder {
            1
        } else {
            candidate.size.div_ceil(cluster_size)
        };
        let first = candidate.first_cluster;
        if needed > count as u64 {
            return nothing(Some("it is bigger than the whole volume"));
        }
        if has(used, first) {
            return nothing(Some(if candidate.is_folder {
                "the folder's cluster is in use again"
            } else {
                "its first cluster is in use by something else now"
            }));
        }

        let needed = needed as usize;
        let mut taken: Vec<u32> = Vec::with_capacity(needed);
        let (mut skipped, mut adopted) = (0u64, false);
        let mut c = first;
        let mut steps = 0u32;
        while taken.len() < needed && steps < count {
            steps += 1;
            if !has(used, c) {
                taken.push(c);
            } else {
                // somebody else's, unless it is a chain that belongs to nobody and that fits
                match chains.get(&c).filter(|chain| taken.len() + chain.len() <= needed) {
                    Some(chain) => {
                        taken.extend_from_slice(chain);
                        adopted = true;
                        c = *chain.last().expect("a chain has clusters");
                    }
                    None => skipped += 1,
                }
            }
            c = if c < count { c + 1 } else { 1 };
        }
        if taken.len() < needed {
            return nothing(Some("there aren't enough free clusters left to hold it"));
        }
        Solo {
            clusters: taken,
            skipped,
            adopted,
            lost: None,
        }
    }
}

/// How far to trust one guess, once it is known what the others want.
fn label(index: usize, solo: Solo, candidates: &[Candidate], wanted_by: &HashMap<u32, Vec<usize>>) -> Guess {
    if let Some(reason) = solo.lost {
        return Guess {
            chances: Recoverability::Lost,
            why: reason.to_string(),
            clusters: Vec::new(),
        };
    }

    // the other deleted files that have their eye on some of the same clusters
    let mut shared = 0u64;
    let mut others: Vec<usize> = Vec::new();
    for c in &solo.clusters {
        if let Some(wanting) = wanted_by.get(c).filter(|w| w.len() > 1) {
            shared += 1;
            for &j in wanting.iter().filter(|&&j| j != index) {
                if !others.contains(&j) {
                    others.push(j);
                }
            }
        }
    }
    let plural = |n: u64| if n == 1 { "" } else { "s" };
    let one_after_another = solo.clusters.windows(2).all(|pair| pair[1] == pair[0] + 1);
    let mine = candidates[index].modified;

    let (chances, mut why) = if shared > 0 {
        let who: Vec<String> = others
            .iter()
            .take(3)
            .map(|&j| {
                let other = &candidates[j];
                let age = match other.modified.cmp(&mine) {
                    std::cmp::Ordering::Greater => "newer",
                    std::cmp::Ordering::Less => "older",
                    std::cmp::Ordering::Equal => "as old",
                };
                format!("{} ({age})", other.path)
            })
            .collect();
        let more = if others.len() > 3 {
            format!(" and {} more", others.len() - 3)
        } else {
            String::new()
        };
        (
            Recoverability::Contested,
            format!(
                "{shared} of its cluster{} {} also wanted by {}{more}, so some of what is there may be theirs",
                plural(shared),
                if shared == 1 { "is" } else { "are" },
                who.join(", ")
            ),
        )
    } else if solo.skipped > 0 || solo.adopted || !one_after_another {
        let why = if solo.skipped > 0 {
            format!(
                "{} cluster{} in use had to be skipped, so it was in pieces or is partly written over",
                solo.skipped,
                plural(solo.skipped)
            )
        } else {
            "its clusters aren't one after the other".to_string()
        };
        (Recoverability::Scattered, why)
    } else {
        (Recoverability::Intact, String::new())
    };
    if chances == Recoverability::Contested {
        if solo.skipped > 0 {
            why.push_str(&format!(
                ", and {} cluster{} in use had to be skipped",
                solo.skipped,
                plural(solo.skipped)
            ));
        }
    } else if chances == Recoverability::Scattered && solo.adopted {
        why.push_str(", and a chain of leaked clusters was taken in");
    }
    Guess {
        chances,
        why,
        clusters: solo.clusters,
    }
}
