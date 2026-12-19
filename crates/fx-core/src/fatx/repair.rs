//! Putting right what `check` finds.
//!
//! A repair looks at the volume the way a check does, and for each problem it can fix it
//! offers the fix as a question for the caller to answer, yes or no. Nothing is changed that
//! wasn't said yes to. Every question comes with an answer that is safe to give: one that loses
//! nothing that can still be read. The other things that can be done about a problem, which
//! might lose something, are only asked about after that one was turned down.
//!
//! The order matters. Chains and entries that are wrong get fixed first, and the check is
//! made again after that, because fixing one thing shows the next (a chain that gets cut
//! leaves a size that doesn't match, and clusters nobody owns). Clusters that no file owns are
//! left for last, and only looked at when no errors are left: with errors, a directory that
//! couldn't be read may be hiding the files that own them.
//!
//! Those leaked clusters are moved into a folder as files by default and not released, as
//! `check` can do, because what is in them may be the only copy of something.

use std::collections::HashSet;

use super::check::{FsckReport, Owned};
use super::name::MAX_LENGTH;
use super::node::{Attributes, Node, NodeId};
use super::volume::{ENTRY_SIZE, FatxVolume, MAX_ENTRIES_PER_DIRECTORY, MAX_FILE_SIZE};
use crate::error::{Error, ErrorKind, Result};
use crate::size;

/// The folder leaked clusters are moved into. `fatx` calls it `lost+found`, but the console
/// doesn't take a "+" in a name, and then no check would ever come back clean.
pub const LOST_FOUND: &str = "lost_found";

/// What the files made out of leaked chains are called, with a number after it.
const RESCUED_PREFIX: &str = "FILE";

/// The note in that folder about what a repair did that its files don't say by themselves.
const NOTE_NAME: &str = "README.txt";

/// A damaged disk can have millions of problems. A repair takes this many in each round and
/// looks again.
pub(super) const MAX_FINDINGS: usize = 5000;

/// How many times it looks again. Each round only goes on if the one before changed something.
const MAX_ROUNDS: usize = 8;

/// How a chain stopped being one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Break {
    /// it points at a cluster that isn't on the volume
    Outside,
    /// it runs into a free cluster or a bad one
    Free,
    /// it comes back to one of its own clusters
    Loop,
    /// it runs into a cluster that is in another chain
    Shared,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Broken {
    pub(super) how: Break,
    /// The last cluster that is fine, which is where the chain would have to end. `None` when
    /// the first cluster is already wrong.
    pub(super) last_good: Option<u32>,
    /// The cluster where it went wrong.
    pub(super) at: u32,
}

/// Why the entries of a folder, whose chain is fine, can't be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unreadable {
    /// some entries have a name length no entry can have
    Names { bad: usize, slots: usize },
    /// it goes on past the entries a console reads
    TooMany,
}

impl Unreadable {
    fn describe(self) -> &'static str {
        match self {
            Unreadable::Names { .. } => "some of its entries had a name length no entry can have",
            Unreadable::TooMany => "it had more entries than a console reads",
        }
    }
}

#[derive(Debug, Clone)]
pub(super) enum Problem {
    /// the entries of a folder can't be read
    UnreadableFolder {
        why: Unreadable,
        is_root: bool,
    },
    FolderWithoutCluster,
    FileWithoutClusters {
        size: u64,
    },
    BrokenChain {
        broken: Broken,
        is_folder: bool,
    },
    /// the size needs more clusters than the chain has
    ShortChain {
        have: u64,
        needed: u64,
    },
    /// the chain has more clusters than the size needs
    LongChain {
        have: u64,
        needed: u64,
    },
}

impl Problem {
    fn tag(&self) -> &'static str {
        match self {
            Problem::UnreadableFolder { .. } => "unreadable-folder",
            Problem::FolderWithoutCluster => "folder-without-cluster",
            Problem::FileWithoutClusters { .. } => "file-without-clusters",
            Problem::BrokenChain { .. } => "broken-chain",
            Problem::ShortChain { .. } => "short-chain",
            Problem::LongChain { .. } => "long-chain",
        }
    }
}

/// A problem found in the tree. The entry is the one that was read from its directory in the
/// check that found this, and is only good until that directory is read again.
#[derive(Debug, Clone)]
pub(super) struct Finding {
    pub(super) entry: NodeId,
    pub(super) path: String,
    pub(super) what: Problem,
}

/// What can be done about something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalKind {
    /// mark the entries of a folder whose name length is impossible as deleted
    MarkBadEntries,
    /// end a folder that goes on past the entries a console reads
    EndFolderEarly,
    /// take a folder that can't be read out of the tree and keep what it held
    TakeOutFolder,
    /// end a chain at the last cluster that is fine
    CutChain,
    /// make a file whose chain is no good an empty one
    EmptyFile,
    /// take an entry out of its directory and leave its clusters alone
    RemoveEntry,
    /// give a file its own copy of the clusters it shares with another
    CopySharedClusters,
    /// change a size to what the chain holds
    FixSize,
    /// release the clusters at the end of a chain that the size has no use for
    TrimChain,
    /// make a file as big as its chain
    GrowFile,
    /// move the chains nobody owns into a folder, as files
    MoveLeakedChains,
    /// release the chains nobody owns
    FreeLeakedChains,
}

/// A question about one fix, for whoever is in charge to answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    pub kind: ProposalKind,
    /// Where the problem is. Empty when it's the volume as a whole.
    pub path: String,
    /// What is wrong, as a sentence that doesn't say where.
    pub problem: String,
    /// What would be done, as a question to say yes or no to.
    pub question: String,
    /// True when saying yes loses nothing that can still be read. Callers that answer by
    /// themselves go by this.
    pub safe: bool,
    /// True when this isn't the first fix offered for the problem, so `problem` was already
    /// said and this is another way out of it.
    pub alternative: bool,
}

/// A folder that couldn't be read and was taken out of the tree.
#[derive(Debug, Clone)]
pub struct TakenOut {
    pub path: String,
    /// The cluster its entries started at, which is where to look for them among the rescued files.
    pub first_cluster: u32,
    /// Why it couldn't be read.
    pub why: String,
}

/// A chain nobody owned that was made a file.
#[derive(Debug, Clone)]
pub struct Rescued {
    pub name: String,
    pub first_cluster: u32,
    pub clusters: u64,
}

/// What a repair did.
#[derive(Debug, Default)]
pub struct Repairs {
    /// The check as it was before anything was changed.
    pub before: FsckReport,
    /// And as it is now.
    pub after: FsckReport,
    /// How many problems were put right.
    pub fixed: u64,
    /// How many were offered a fix that was turned down.
    pub declined: u64,
    /// Leaked chains that now are files, and how many clusters they hold.
    pub moved_files: u64,
    pub moved_clusters: u64,
    /// Where they are.
    pub moved_to: Option<String>,
    /// Which file each of them became.
    pub rescued: Vec<Rescued>,
    /// Folders that couldn't be read and were taken out, and the note that says which they were.
    pub taken_out: Vec<TakenOut>,
    pub note: Option<String>,
    /// Clusters released, either leaked ones or ones past the end of a file.
    pub freed_clusters: u64,
    /// Things that came up and the reason something couldn't be done.
    pub notes: Vec<String>,
}

enum Outcome {
    Done,
    Refused,
}

/// What a folder's entries hold, as they are on the volume.
pub(super) struct RawEntries {
    /// The cluster, and the slot in it, of each entry whose name length no entry can have.
    bad: Vec<(u32, usize)>,
    /// How many entries there are before the end of the folder, or before one too many.
    slots: usize,
}

/// A run of leaked clusters that will be one file.
pub(super) struct Piece {
    pub(super) first: u32,
    pub(super) last: u32,
    pub(super) length: u64,
    /// Its end has to be written, because the chain went on to somewhere it can't.
    pub(super) cut: bool,
}

fn ask(
    decide: &mut impl FnMut(&Proposal) -> bool,
    kind: ProposalKind,
    finding: &Finding,
    problem: &str,
    question: String,
    safe: bool,
    alternative: bool,
) -> bool {
    decide(&Proposal {
        kind,
        path: finding.path.clone(),
        problem: problem.to_string(),
        question,
        safe,
        alternative,
    })
}

fn plural(count: u64) -> &'static str {
    if count == 1 { "" } else { "s" }
}

impl FatxVolume {
    /// Puts right what can be put right, asking `decide` about every change first. Say yes to
    /// a [`Proposal`] and it is done, say no and it is left as it is.
    ///
    /// It never goes on to look at leaked clusters while errors are left, whatever is said. It
    /// re-reads every directory, so handles handed out before are stale afterwards.
    pub fn repair(
        &mut self,
        mut decide: impl FnMut(&Proposal) -> bool,
        mut status: impl FnMut(&str),
    ) -> Result<Repairs> {
        self.require_writable()?;
        // the count of free clusters has to be right for what is allocated and released here
        if !self.free_known {
            self.scan_free_space(|_| {})?;
        }

        let mut out = Repairs::default();
        let mut refused: HashSet<(String, &'static str)> = HashSet::new();
        let mut analysis = self.analyse(&mut status)?;
        out.before = analysis.report.clone();

        let mut rounds = 0;
        loop {
            let findings = std::mem::take(&mut analysis.findings);
            let mut changed = false;
            for finding in &findings {
                let key = (finding.path.clone(), finding.what.tag());
                if refused.contains(&key) {
                    continue;
                }
                match self.put_right(finding, &mut decide, &mut out)? {
                    Outcome::Done => {
                        out.fixed += 1;
                        changed = true;
                    }
                    Outcome::Refused => {
                        out.declined += 1;
                        refused.insert(key);
                    }
                }
            }
            if !changed {
                break;
            }
            self.flush()?;
            // what was fixed shows what is left, so look again
            analysis = self.analyse(&mut status)?;
            rounds += 1;
            if rounds >= MAX_ROUNDS {
                out.notes
                    .push("stopped after several rounds of repairs, run it again to see if there is more".into());
                break;
            }
        }

        if analysis.report.errors() == 0 {
            self.repair_leaked(&analysis.owned, &mut decide, &mut out)?;
        } else {
            let (_, leaked) = self.orphan_bitmap(&analysis.owned)?;
            if leaked > 0 {
                out.notes.push(format!(
                    "{leaked} leaked clusters were left alone, because while there are errors it isn't certain that nothing owns them"
                ));
            }
        }

        if !out.taken_out.is_empty() {
            self.write_rescue_note(&mut out)?;
        }

        self.flush()?;
        out.after = self.check(false, |text| status(text))?;
        Ok(out)
    }

    fn put_right(
        &mut self,
        finding: &Finding,
        decide: &mut impl FnMut(&Proposal) -> bool,
        out: &mut Repairs,
    ) -> Result<Outcome> {
        let cs = self.geometry.cluster_size as u64;
        let id = finding.entry;
        match &finding.what {
            Problem::UnreadableFolder { why, is_root } => {
                self.put_unreadable_right(finding, *why, *is_root, decide, out)
            }
            Problem::FolderWithoutCluster => {
                let problem = "the folder has no cluster of its own";
                if !ask(
                    decide,
                    ProposalKind::RemoveEntry,
                    finding,
                    problem,
                    "Remove its entry?".into(),
                    true,
                    false,
                ) {
                    return Ok(Outcome::Refused);
                }
                self.remove_entry(id)?;
                Ok(Outcome::Done)
            }
            Problem::FileWithoutClusters { size } => {
                let problem = format!("it is {size} bytes but has no clusters");
                if !ask(
                    decide,
                    ProposalKind::EmptyFile,
                    finding,
                    &problem,
                    "Make it an empty file?".into(),
                    true,
                    false,
                ) {
                    return Ok(Outcome::Refused);
                }
                self.empty_file(id)?;
                Ok(Outcome::Done)
            }
            Problem::BrokenChain { broken, is_folder } => {
                self.put_chain_right(finding, *broken, *is_folder, decide, out)
            }
            Problem::ShortChain { have, needed } => {
                let new_size = (have * cs).min(MAX_FILE_SIZE);
                let problem = format!("its size needs {needed} clusters but the chain has {have}");
                if !ask(
                    decide,
                    ProposalKind::FixSize,
                    finding,
                    &problem,
                    format!("Set its size to {new_size} bytes, which is what the chain holds?"),
                    true,
                    false,
                ) {
                    return Ok(Outcome::Refused);
                }
                self.nodes[id.0].size = new_size;
                self.write_entry(id)?;
                Ok(Outcome::Done)
            }
            Problem::LongChain { have, needed } => {
                let extra = have - needed;
                let problem = format!(
                    "its chain has {extra} more cluster{} than its size needs",
                    plural(extra)
                );
                if ask(
                    decide,
                    ProposalKind::TrimChain,
                    finding,
                    &problem,
                    format!("Release {} of them?", if extra == 1 { "that one" } else { "those" }),
                    false,
                    false,
                ) {
                    self.trim_chain(id, *needed)?;
                    out.freed_clusters += extra;
                    return Ok(Outcome::Done);
                }
                let new_size = (have * cs).min(MAX_FILE_SIZE);
                if ask(
                    decide,
                    ProposalKind::GrowFile,
                    finding,
                    &problem,
                    format!("Make the file {new_size} bytes instead, so that its chain is all in use?"),
                    false,
                    true,
                ) {
                    self.nodes[id.0].size = new_size;
                    self.write_entry(id)?;
                    return Ok(Outcome::Done);
                }
                Ok(Outcome::Refused)
            }
        }
    }

    fn put_chain_right(
        &mut self,
        finding: &Finding,
        broken: Broken,
        is_folder: bool,
        decide: &mut impl FnMut(&Proposal) -> bool,
        out: &mut Repairs,
    ) -> Result<Outcome> {
        let Broken { how, last_good, at } = broken;
        let problem = match how {
            Break::Outside => format!("the chain points at cluster {at}, which is outside the volume"),
            Break::Free => format!(
                "the chain runs into a free or bad cluster after cluster {}",
                last_good.unwrap_or(0)
            ),
            Break::Loop => format!("the chain comes back to its own cluster {at}"),
            Break::Shared => format!("the chain runs into cluster {at}, which is in another chain"),
        };

        // A file that shares clusters can be given its own copy of them, and then nothing is
        // lost for either. A folder can't: its copy would list the same files a second time.
        let mut offered_copy = false;
        if how == Break::Shared && !is_folder {
            let tail = self.chain_from(at)?;
            let need = tail.len() as u64;
            let room = self.free_bytes() / self.geometry.cluster_size as u64;
            if need > room {
                out.notes.push(format!(
                    "{}: there isn't enough free space to give it its own copy of the {need} clusters it shares",
                    finding.path
                ));
            } else {
                offered_copy = true;
                if ask(
                    decide,
                    ProposalKind::CopySharedClusters,
                    finding,
                    &problem,
                    format!("Give it its own copy of the {need} cluster{} it shares?", plural(need)),
                    true,
                    false,
                ) {
                    self.copy_tail(finding.entry, last_good, &tail)?;
                    return Ok(Outcome::Done);
                }
            }
        }

        let id = finding.entry;
        match last_good {
            Some(prev) => {
                let question = if offered_copy {
                    format!("Cut its chain after cluster {prev} instead, so that it stops before the shared clusters?")
                } else {
                    format!("Cut its chain after cluster {prev}?")
                };
                if ask(
                    decide,
                    ProposalKind::CutChain,
                    finding,
                    &problem,
                    question,
                    !offered_copy,
                    offered_copy,
                ) {
                    self.cut_chain(id, prev)?;
                    return Ok(Outcome::Done);
                }
            }
            None if !is_folder => {
                let question = if offered_copy {
                    "Make it an empty file instead?"
                } else {
                    "Make it an empty file?"
                };
                if ask(
                    decide,
                    ProposalKind::EmptyFile,
                    finding,
                    &problem,
                    question.into(),
                    !offered_copy,
                    offered_copy,
                ) {
                    self.empty_file(id)?;
                    return Ok(Outcome::Done);
                }
            }
            None => {}
        }

        // Taking the entry out is the last resort for a file that shares clusters. For a
        // folder that doesn't start on a valid cluster it's the only fix there is.
        let only_fix = last_good.is_none() && is_folder;
        if how == Break::Shared || only_fix {
            let question = if only_fix {
                "Remove its entry?"
            } else {
                "Remove its entry instead? Its clusters stay with the other chain."
            };
            if ask(
                decide,
                ProposalKind::RemoveEntry,
                finding,
                &problem,
                question.into(),
                only_fix,
                !only_fix,
            ) {
                self.remove_entry(id)?;
                return Ok(Outcome::Done);
            }
        }
        Ok(Outcome::Refused)
    }

    // ---- the fixes ----

    /// Takes the entry out of its directory without touching its clusters, which may be
    /// somebody else's.
    /// A folder whose chain is fine but whose entries can't be read. What can be done is to
    /// drop the entries that can't be right, and when that isn't enough, or isn't wanted, to take
    /// the folder out. Nothing is freed: the clusters of the folder and of what was in it are left
    /// for the leaked ones to be moved into [`LOST_FOUND`].
    fn put_unreadable_right(
        &mut self,
        finding: &Finding,
        why: Unreadable,
        is_root: bool,
        decide: &mut impl FnMut(&Proposal) -> bool,
        out: &mut Repairs,
    ) -> Result<Outcome> {
        let id = finding.entry;
        let (problem, kind, question, safe) = match why {
            Unreadable::Names { bad, slots } => (
                format!(
                    "{bad} of the folder's {slots} entries {} a name length no entry can have, so it can't be read",
                    if bad == 1 { "has" } else { "have" }
                ),
                ProposalKind::MarkBadEntries,
                if bad == 1 {
                    format!(
                        "Mark it as deleted? It can't be read as it is, and any data it pointed at is kept in {LOST_FOUND}."
                    )
                } else {
                    format!(
                        "Mark them as deleted? They can't be read as they are, and any data they pointed at is kept in {LOST_FOUND}."
                    )
                },
                true,
            ),
            Unreadable::TooMany => (
                format!(
                    "the folder has more than {MAX_ENTRIES_PER_DIRECTORY} entries, which is as many as a console reads, so it can't be read"
                ),
                ProposalKind::EndFolderEarly,
                format!(
                    "End it after the first {MAX_ENTRIES_PER_DIRECTORY}? The entries after those are dropped, and the data they pointed at is kept in {LOST_FOUND} as files without names."
                ),
                false,
            ),
        };
        if ask(decide, kind, finding, &problem, question, safe, false) {
            match why {
                Unreadable::Names { .. } => self.mark_bad_entries(id)?,
                Unreadable::TooMany => self.end_folder_early(id)?,
            }
            return Ok(Outcome::Done);
        }
        // the root has no entry to take out, all that can be done about it is what was asked
        if is_root {
            return Ok(Outcome::Refused);
        }
        let take_out = format!(
            "Take the folder out instead? Its entries are dropped, and the names in them with it. What it held is kept in {LOST_FOUND} as files, and a note there says which folder it was."
        );
        if !ask(
            decide,
            ProposalKind::TakeOutFolder,
            finding,
            &problem,
            take_out,
            false,
            true,
        ) {
            return Ok(Outcome::Refused);
        }
        let first = self.nodes[id.0].first_cluster;
        self.remove_entry(id)?;
        out.taken_out.push(TakenOut {
            path: finding.path.clone(),
            first_cluster: first,
            why: why.describe().to_string(),
        });
        Ok(Outcome::Done)
    }

    /// The clusters a folder is made of, in order. Its chain has to have been read.
    fn folder_clusters(&self, dir: NodeId) -> Vec<u32> {
        let mut clusters = Vec::new();
        if let Some(map) = self.nodes[dir.0].map.as_ref() {
            for e in map.extents() {
                for i in 0..e.length {
                    clusters.push(e.disk + i as u32);
                }
            }
        }
        clusters
    }

    /// What is in the entries of a folder whose chain is fine, looked at without trusting any of
    /// them. It stops where reading the folder would: at the end of the entries, or at the one
    /// that is more than a console reads.
    pub(super) fn raw_entries(&mut self, dir: NodeId) -> Result<RawEntries> {
        self.ensure_map(dir)?;
        let mut buffer = vec![0u8; self.geometry.cluster_size as usize];
        let mut slots = 0;
        let mut bad = Vec::new();
        'clusters: for cluster in self.folder_clusters(dir) {
            self.device
                .read_at(self.geometry.cluster_offset(cluster), &mut buffer)?;
            for i in 0..self.entries_per_cluster {
                let len = buffer[i * ENTRY_SIZE];
                if len == 0x00 || len == 0xFF {
                    break 'clusters;
                }
                slots += 1;
                if slots > MAX_ENTRIES_PER_DIRECTORY {
                    break 'clusters;
                }
                if len != 0xE5 && len as usize > MAX_LENGTH {
                    bad.push((cluster, i));
                }
            }
        }
        Ok(RawEntries { bad, slots })
    }

    /// Why a folder that couldn't be read couldn't be, when it is something a repair can put right.
    pub(super) fn why_unreadable(&mut self, dir: NodeId) -> Result<Option<Unreadable>> {
        let raw = match self.raw_entries(dir) {
            Ok(raw) => raw,
            Err(Error::Fatx { .. }) => return Ok(None),
            Err(other) => return Err(other),
        };
        Ok(if !raw.bad.is_empty() {
            Some(Unreadable::Names {
                bad: raw.bad.len(),
                slots: raw.slots,
            })
        } else if raw.slots > MAX_ENTRIES_PER_DIRECTORY {
            Some(Unreadable::TooMany)
        } else {
            None
        })
    }

    /// Marks the entries of a folder whose name length is impossible as deleted. The rest of each
    /// entry is left as it is, and the entries after it are still where they were.
    fn mark_bad_entries(&mut self, dir: NodeId) -> Result<()> {
        let raw = self.raw_entries(dir)?;
        let mut buffer = vec![0u8; self.geometry.cluster_size as usize];
        let mut at = 0;
        while at < raw.bad.len() {
            let cluster = raw.bad[at].0;
            let offset = self.geometry.cluster_offset(cluster);
            self.device.read_at(offset, &mut buffer)?;
            while at < raw.bad.len() && raw.bad[at].0 == cluster {
                buffer[raw.bad[at].1 * ENTRY_SIZE] = 0xE5;
                at += 1;
            }
            self.device.write_at(offset, &buffer)?;
        }
        self.nodes[dir.0].children = None;
        Ok(())
    }

    /// Ends a folder with too many entries after the ones a console reads.
    fn end_folder_early(&mut self, dir: NodeId) -> Result<()> {
        self.ensure_map(dir)?;
        let clusters = self.folder_clusters(dir);
        let at = MAX_ENTRIES_PER_DIRECTORY;
        let cluster = clusters[at / self.entries_per_cluster];
        let slot = at % self.entries_per_cluster;
        self.device.write_at(
            self.geometry.cluster_offset(cluster) + (slot * ENTRY_SIZE) as u64,
            &[0xFF],
        )?;
        self.nodes[dir.0].children = None;
        Ok(())
    }

    /// Says in [`LOST_FOUND`] which folders were taken out and where what they held went, because
    /// a file called `FILE004` doesn't say that by itself.
    fn write_rescue_note(&mut self, out: &mut Repairs) -> Result<()> {
        let folder = match self.rescue_folder() {
            Ok(folder) => folder,
            Err(err @ Error::Fatx { .. }) => {
                out.notes.push(format!(
                    "couldn't make the folder {LOST_FOUND} for the note about the folders taken out: {err}"
                ));
                return Ok(());
            }
            Err(other) => return Err(other),
        };
        let printable = |text: &str| -> String {
            text.chars()
                .map(|c| if (' '..='~').contains(&c) { c } else { '?' })
                .collect()
        };
        let mut text = String::new();
        text.push_str("freeXplorer-rs took these folders out of the volume, because their entries couldn't be read.\n");
        text.push_str(
            "The entries of a folder, and the names in them, are gone. What the folder and the files in it used\n",
        );
        text.push_str(
            "were not released: they are in this folder as files called FILE and a number, which say nothing\n",
        );
        text.push_str(
            "by themselves. The file that starts where a folder's entries started holds them as they were.\n\n",
        );
        for taken in &out.taken_out {
            text.push_str(&format!("{}\n", printable(&taken.path)));
            text.push_str(&format!("  why: {}\n", taken.why));
            text.push_str(&format!("  its entries started at cluster {}\n", taken.first_cluster));
            match out.rescued.iter().find(|r| r.first_cluster == taken.first_cluster) {
                Some(rescued) => text.push_str(&format!("  they are in the file {}\n\n", rescued.name)),
                None => text.push_str("  they were not moved into a file yet\n\n"),
            }
        }
        if !out.rescued.is_empty() {
            text.push_str("What was moved into files by this repair, and the cluster each starts at:\n");
            for rescued in out.rescued.iter().take(500) {
                text.push_str(&format!(
                    "  {}  cluster {}  {} cluster{}\n",
                    rescued.name,
                    rescued.first_cluster,
                    rescued.clusters,
                    plural(rescued.clusters)
                ));
            }
            if out.rescued.len() > 500 {
                text.push_str(&format!("  and {} more\n", out.rescued.len() - 500));
            }
        }
        match self.append_note(folder, &text) {
            Ok(path) => out.note = Some(path),
            Err(err @ Error::Fatx { .. }) => {
                out.notes
                    .push(format!("couldn't write the note about the folders taken out: {err}"));
            }
            Err(other) => return Err(other),
        }
        Ok(())
    }

    /// Adds to the note in a folder, or makes it. A note from an earlier repair stays.
    fn append_note(&mut self, folder: NodeId, text: &str) -> Result<String> {
        let (id, offset) = match self.find_child(folder, NOTE_NAME)? {
            Some(existing) if !self.nodes[existing.0].is_directory() => (existing, self.nodes[existing.0].size),
            Some(_) => {
                return Err(Error::fatx(
                    ErrorKind::AlreadyExists,
                    format!("{NOTE_NAME} is a folder, the note can't go there"),
                ));
            }
            None => (self.create_file(folder, NOTE_NAME)?, 0),
        };
        let mut bytes = Vec::new();
        if offset > 0 {
            bytes.extend_from_slice(b"\n----\n\n");
        }
        bytes.extend_from_slice(text.as_bytes());
        self.write(id, offset, &bytes)?;
        Ok(self.path_of(id))
    }

    fn remove_entry(&mut self, id: NodeId) -> Result<()> {
        self.detach(id)?;
        self.nodes[id.0].deleted = true;
        self.nodes[id.0].map = None;
        self.dirty.remove(&id);
        Ok(())
    }

    fn empty_file(&mut self, id: NodeId) -> Result<()> {
        self.nodes[id.0].first_cluster = 0;
        self.nodes[id.0].size = 0;
        self.nodes[id.0].map = None;
        self.write_entry(id)?;
        self.dirty.remove(&id);
        Ok(())
    }

    /// Makes `last` the end of the chain it is in.
    fn cut_chain(&mut self, id: NodeId, last: u32) -> Result<()> {
        let eoc = self.geometry.end_of_chain();
        self.set_fat(last, eoc)?;
        self.nodes[id.0].map = None;
        self.fat.flush()
    }

    /// Ends a file's chain after the clusters its size needs and releases what is past that.
    fn trim_chain(&mut self, id: NodeId, needed: u64) -> Result<()> {
        let first = self.nodes[id.0].first_cluster;
        self.nodes[id.0].map = None;
        if needed == 0 {
            // the entry first: if it stops here, what is left is leaked clusters and not a shared chain
            self.nodes[id.0].first_cluster = 0;
            self.write_entry(id)?;
            self.dirty.remove(&id);
            self.free_chain(first)?;
            return self.fat.flush();
        }
        let mut last = first;
        for _ in 1..needed {
            last = self.fat.get(last)?;
        }
        let rest = self.fat.get(last)?;
        let eoc = self.geometry.end_of_chain();
        self.set_fat(last, eoc)?;
        self.free_chain(rest)?;
        self.fat.flush()
    }

    /// The clusters of a chain from `first` on, stopping where it stops being one.
    fn chain_from(&mut self, first: u32) -> Result<Vec<u32>> {
        let count = self.geometry.cluster_count;
        let mut seen = HashSet::new();
        let mut chain = Vec::new();
        let mut c = first;
        while c >= 1 && c <= count && seen.insert(c) {
            chain.push(c);
            let next = self.fat.get(c)?;
            if next >= self.geometry.end_threshold() || next == 0 || next == self.geometry.bad_cluster() {
                break;
            }
            c = next;
        }
        Ok(chain)
    }

    /// Gives a file its own copy of `tail`, the clusters it shares, in place of them. The copy
    /// is written first and only then linked in, so if this stops half way the file is as it was.
    fn copy_tail(&mut self, id: NodeId, last_good: Option<u32>, tail: &[u32]) -> Result<()> {
        let need = tail.len() as u64;
        let runs = self
            .find_free(need, self.hint)?
            .ok_or_else(|| Error::fatx(ErrorKind::DiskFull, "there isn't enough free space on the volume"))?;
        let fresh: Vec<u32> = runs.iter().flat_map(|&(start, length)| start..start + length).collect();

        let eoc = self.geometry.end_of_chain();
        for (i, &c) in fresh.iter().enumerate() {
            let next = fresh.get(i + 1).copied().unwrap_or(eoc);
            self.set_fat(c, next)?;
        }
        let mut buffer = vec![0u8; self.geometry.cluster_size as usize];
        for (&from, &to) in tail.iter().zip(&fresh) {
            self.device.read_at(self.geometry.cluster_offset(from), &mut buffer)?;
            self.device.write_at(self.geometry.cluster_offset(to), &buffer)?;
        }
        self.fat.flush()?;
        self.device.flush()?;

        match last_good {
            Some(prev) => self.set_fat(prev, fresh[0])?,
            None => {
                self.nodes[id.0].first_cluster = fresh[0];
                self.write_entry(id)?;
                self.dirty.remove(&id);
            }
        }
        self.nodes[id.0].map = None;
        self.fat.flush()
    }

    // ---- leaked clusters ----

    fn repair_leaked(
        &mut self,
        owned: &Owned,
        decide: &mut impl FnMut(&Proposal) -> bool,
        out: &mut Repairs,
    ) -> Result<()> {
        let (bits, leaked) = self.orphan_bitmap(owned)?;
        if leaked == 0 {
            return Ok(());
        }
        let cs = self.geometry.cluster_size as u64;
        let pieces = self.leaked_pieces(&bits, (MAX_FILE_SIZE / cs).max(1))?;
        let files = pieces.len() as u64;
        let problem = format!(
            "{leaked} cluster{} ({}) {} marked used but {} to nothing",
            plural(leaked),
            size::format(leaked * cs),
            if leaked == 1 { "is" } else { "are" },
            if leaked == 1 { "belongs" } else { "belong" }
        );
        let move_it = Proposal {
            kind: ProposalKind::MoveLeakedChains,
            path: String::new(),
            problem: problem.clone(),
            question: format!(
                "Move {} to {LOST_FOUND} as {files} file{}?",
                if leaked == 1 { "it" } else { "them" },
                plural(files)
            ),
            safe: true,
            alternative: false,
        };
        let mut turned_down = false;
        if decide(&move_it) {
            if self.move_leaked(&pieces, out)? > 0 {
                out.fixed += 1;
                return Ok(());
            }
            // nothing could be moved, the notes say why, and releasing is still an option
        } else {
            turned_down = true;
        }

        let release_it = Proposal {
            kind: ProposalKind::FreeLeakedChains,
            path: String::new(),
            problem,
            question: format!(
                "Release {} instead? Whatever {} hold{} is lost.",
                if leaked == 1 { "it" } else { "them" },
                if leaked == 1 { "it" } else { "they" },
                if leaked == 1 { "s" } else { "" }
            ),
            safe: false,
            alternative: true,
        };
        if decide(&release_it) {
            let mut released = 0;
            for (word_index, &word) in bits.iter().enumerate() {
                let mut pending = word;
                while pending != 0 {
                    let bit = pending.trailing_zeros() as usize;
                    self.set_fat((word_index * 64 + bit) as u32, 0)?;
                    released += 1;
                    pending &= pending - 1;
                }
            }
            self.fat.flush()?;
            out.freed_clusters += released;
            out.fixed += 1;
        } else if turned_down || out.moved_files == 0 {
            out.declined += 1;
        }
        Ok(())
    }

    /// Sorts the leaked clusters into the files they will be. A chain is followed from its
    /// start, which is a cluster that no other leaked cluster points at. What is left after
    /// those are loops, and each of those is cut open where it is first met. A chain that goes
    /// on to somewhere that isn't leaked is ended where the leaked part does, and one that is
    /// longer than a file can be is split.
    pub(super) fn leaked_pieces(&mut self, bits: &[u64], longest: u64) -> Result<Vec<Piece>> {
        let count = self.geometry.cluster_count;
        let has = |set: &[u64], c: u32| c >= 1 && c <= count && set[(c >> 6) as usize] & (1u64 << (c & 63)) != 0;
        let put = |set: &mut [u64], c: u32| set[(c >> 6) as usize] |= 1u64 << (c & 63);

        let mut pointed_at = vec![0u64; bits.len()];
        for c in 1..=count {
            if has(bits, c) {
                let next = self.fat.get(c)?;
                if has(bits, next) {
                    put(&mut pointed_at, next);
                }
            }
        }

        let mut seen = vec![0u64; bits.len()];
        let mut pieces = Vec::new();
        for starts_only in [true, false] {
            for start in 1..=count {
                if !has(bits, start) || has(&seen, start) || (starts_only && has(&pointed_at, start)) {
                    continue;
                }
                let (mut first, mut c, mut length) = (start, start, 0u64);
                loop {
                    put(&mut seen, c);
                    length += 1;
                    let next = self.fat.get(c)?;
                    if next >= self.geometry.end_threshold() {
                        pieces.push(Piece {
                            first,
                            last: c,
                            length,
                            cut: false,
                        });
                        break;
                    }
                    if !has(bits, next) || has(&seen, next) {
                        pieces.push(Piece {
                            first,
                            last: c,
                            length,
                            cut: true,
                        });
                        break;
                    }
                    if length == longest {
                        pieces.push(Piece {
                            first,
                            last: c,
                            length,
                            cut: true,
                        });
                        first = next;
                        length = 0;
                    }
                    c = next;
                }
            }
        }
        Ok(pieces)
    }

    /// Makes the folder and a file in it for each piece, until there is no more room. Says how
    /// many it made.
    fn move_leaked(&mut self, pieces: &[Piece], out: &mut Repairs) -> Result<usize> {
        let folder = match self.rescue_folder() {
            Ok(folder) => folder,
            Err(err @ Error::Fatx { .. }) => {
                out.notes.push(format!("couldn't make the folder {LOST_FOUND}: {err}"));
                return Ok(0);
            }
            Err(other) => return Err(other),
        };
        let first_number = self.next_rescued_number(folder)?;
        let cs = self.geometry.cluster_size as u64;
        let eoc = self.geometry.end_of_chain();

        let mut moved = 0;
        for (number, piece) in (first_number..).zip(pieces) {
            let slot = match self.reserve_slot(folder) {
                Ok(slot) => slot,
                // the folder or the volume is full
                Err(Error::Fatx { .. }) => break,
                Err(other) => return Err(other),
            };
            if piece.cut {
                self.set_fat(piece.last, eoc)?;
            }
            let mut node = Node::new(&format!("{RESCUED_PREFIX}{number:03}"), Attributes::NONE);
            node.first_cluster = piece.first;
            node.size = (piece.length * cs).min(MAX_FILE_SIZE);
            let now = self.now();
            node.created = now;
            node.modified = now;
            node.accessed = now;
            let id = self.alloc(node);
            self.attach(folder, id, slot)?;
            moved += 1;
            out.moved_clusters += piece.length;
            out.rescued.push(Rescued {
                name: format!("{RESCUED_PREFIX}{number:03}"),
                first_cluster: piece.first,
                clusters: piece.length,
            });
        }
        self.fat.flush()?;
        out.moved_files += moved as u64;
        out.moved_to = Some(self.path_of(folder));
        if moved < pieces.len() {
            out.notes.push(format!(
                "{} of the {} leaked chains didn't fit in {LOST_FOUND}, move some files out of it and run the repair again",
                pieces.len() - moved,
                pieces.len()
            ));
        }
        Ok(moved)
    }

    /// The folder for what is found, made when there isn't one yet.
    fn rescue_folder(&mut self) -> Result<NodeId> {
        let root = self.root;
        for n in 0..10 {
            let name = if n == 0 {
                LOST_FOUND.to_string()
            } else {
                format!("{LOST_FOUND}{}", n + 1)
            };
            match self.find_child(root, &name)? {
                Some(existing) if self.nodes[existing.0].is_directory() => return Ok(existing),
                // a file has that name, try the next
                Some(_) => continue,
                None => return self.create_directory(root, &name),
            }
        }
        Err(Error::fatx(
            ErrorKind::AlreadyExists,
            format!("every name like {LOST_FOUND} is taken by a file"),
        ))
    }

    /// One more than the highest number among the files that are already in the folder.
    fn next_rescued_number(&mut self, folder: NodeId) -> Result<u64> {
        let mut next = 0;
        for child in self.children(folder)? {
            let upper = child.name.to_ascii_uppercase();
            if let Some(digits) = upper.strip_prefix(RESCUED_PREFIX)
                && !digits.is_empty()
                && digits.bytes().all(|b| b.is_ascii_digit())
                && let Ok(n) = digits.parse::<u64>()
            {
                next = next.max(n + 1);
            }
        }
        Ok(next)
    }
}
