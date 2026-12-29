//! What a level's map would hold, whatever its size: the build of
//! `prepare` measured instead of refused. Nothing is written.
//!
//! The raw resources are emptied before the layout, so a level past the raw
//! pointers' 30 bits is measured too. The file is the raws laid end to end
//! as the builder lays them, then the rest of the emptied build.
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher as _};
use std::path::Path;

use content_hash::Sha256;
use map::TagId;
use map::build::{Block, FixupKind, PAGE, RawId, RawRef, TagPayload, TagSet};
use tags::repo::{TagKey, WGEO};

use super::{LevelRef, Prepared, file_size_limit, prepare};
use crate::sandbox::Resolved;

/// The file header, which the first raw resource follows.
const HEADER: u64 = 0x800;
/// The least alignment of a raw resource, and that of the tables after them.
const SECTOR: u64 = 0x200;
/// How finely [`Piece::repeated`] looks.
const GRAIN: usize = 0x800;

/// A raw resource of the map.
#[derive(Clone, Debug)]
pub struct Piece {
    pub bytes: u64,
    pub align: u32,
    pub hash: Sha256,
    /// Of `bytes`, those in 2 KiB runs that this or an earlier resource
    /// holds already. Runs of one byte value are not counted.
    pub repeated: u64,
    /// The tags it is for, by index in [`Size::tags`]: a sound's samples are
    /// the first sound's that placed them, though the `ugh!` tag points at
    /// them. Empty when nothing names it.
    pub owners: Vec<usize>,
    /// It is the region of low-detail pictures.
    pub low_detail: bool,
    /// Its bytes, kept for a structure's wide geometry only.
    pub held: Vec<u8>,
}

/// A tag of the map.
#[derive(Clone, Debug)]
pub struct Tag {
    pub key: TagKey,
    /// Bytes in the ordinary metadata; 0 for a structure and its lightmap,
    /// which [`Laid::structures`] has.
    pub metadata: u64,
    /// The tags it names, by index in [`Size::tags`].
    pub names: Vec<usize>,
}

/// Where the emptied build put things.
#[derive(Clone, Debug)]
pub struct Laid {
    /// The finished file's length.
    pub total: u64,
    /// The end of the raw resources in it.
    pub raw_end: u64,
    /// Each structure's region, with its lightmap.
    pub structures: Vec<u64>,
    /// The ordinary metadata.
    pub metadata: u64,
    /// The tag memory it takes, and the most the cache type may.
    pub memory: u64,
    pub memory_limit: u64,
}

/// A level's map, measured.
#[derive(Clone, Debug)]
pub struct Size {
    pub laid: Laid,
    /// The most the file may be ([`file_size_limit`]).
    pub limit: Option<u64>,
    pub pieces: Vec<Piece>,
    pub tags: Vec<Tag>,
    /// The scenario and the globals, by index in [`Self::tags`].
    pub roots: Vec<usize>,
}

impl Size {
    /// By how much the file is over its limit.
    pub fn over(&self) -> Option<u64> {
        self.limit.and_then(|limit| self.laid.total.checked_sub(limit)).filter(|over| *over > 0)
    }

    /// The raw resources' bytes by the group of the tag each is for, the
    /// most first.
    pub fn by_group(&self) -> Vec<(String, u64)> {
        let mut sums: HashMap<String, u64> = HashMap::new();
        for piece in &self.pieces {
            let group = piece.owners.first().map_or_else(|| "none".to_owned(), |&at| self.tags[at].key.group.to_string());
            *sums.entry(group).or_default() += piece.bytes;
        }
        let mut sums: Vec<_> = sums.into_iter().collect();
        sums.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        sums
    }

    /// Bytes of the raw resources, without the gaps between them.
    pub fn local(&self) -> u64 {
        self.pieces.iter().map(|p| p.bytes).sum()
    }

    /// For each tag, the one that names it on a shortest way from a root,
    /// and the first of that way after the root. A tag no root reaches has
    /// neither.
    pub fn ways(&self) -> Vec<Option<Way>> {
        let mut ways = vec![None; self.tags.len()];
        for &root in &self.roots {
            ways[root] = Some(Way { by: root, first: root });
        }
        let mut next: VecDeque<usize> = self.roots.iter().copied().collect();
        while let Some(at) = next.pop_front() {
            let from = ways[at].expect("queued with its way");
            for &tag in &self.tags[at].names {
                if ways[tag].is_some() {
                    continue;
                }
                let first = if self.roots.contains(&at) { tag } else { from.first };
                ways[tag] = Some(Way { by: at, first });
                next.push_back(tag);
            }
        }
        ways
    }
}

/// How the level reaches a tag ([`Size::ways`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Way {
    pub by: usize,
    pub first: usize,
}

/// Measures the map of `level` under sandbox `target`, over the limit or
/// not. An error is one the build itself gives before it knows the size.
pub fn measure(store: &Path, set: &Resolved, level: &LevelRef, target: &str) -> Result<Size, String> {
    let Prepared { tagset, parts, .. } = prepare(store, set, level, target, None, false, None)?;
    of(tagset, &parts.samples, file_size_limit(level))
        .map_err(|e| super::build_error(level, target, e))
}

/// Measures `set`, whose sounds placed the raw resources `samples`.
fn of(mut set: TagSet, samples: &[(TagKey, std::ops::Range<usize>)], limit: Option<u64>) -> map::Result<Size> {
    let (mut tags, slots) = tags_of(&set);
    let mut pieces = pieces_of(&set);
    let by_key: HashMap<&TagKey, usize> = tags.iter().enumerate().map(|(at, tag)| (&tag.key, at)).collect();
    let mut sampled = HashSet::new();
    for (key, range) in samples {
        sampled.extend(range.clone());
        let Some(&owner) = by_key.get(key) else { continue };
        for piece in &mut pieces[range.clone()] {
            piece.owners.push(owner);
        }
    }
    for (slot, entry) in set.slots.iter().enumerate() {
        let (Some(&at), Some(tag)) = (slots.get(&slot), &entry.tag) else { continue };
        let mut named = Named::default();
        match &tag.payload {
            TagPayload::Built(root) => named.walk(root),
            TagPayload::Alias { tag, .. } => named.tag(*tag),
            TagPayload::Empty | TagPayload::Pinned { .. } => {}
        }
        tags[at].names = named.tags.iter().filter_map(|slot| slots.get(slot).copied()).collect();
        for raw in named.raws {
            // The gestalt points at every sound's samples.
            if sampled.contains(&raw) {
                continue;
            }
            if let Some(piece) = pieces.get_mut(raw) {
                piece.owners.push(at);
            }
        }
    }
    let roots = [set.scenario, set.globals].iter().filter_map(|id| slots.get(&id.index()).copied()).collect();
    let (laid, metadata, raws) = lay(&mut set)?;
    for (piece, bytes) in pieces.iter_mut().zip(raws) {
        if piece.owners.first().is_some_and(|&owner| tags[owner].key.group == WGEO) {
            piece.held = bytes;
        }
    }
    for (slot, at) in slots {
        tags[at].metadata = metadata[slot];
    }
    Ok(Size { laid, limit, pieces, tags, roots })
}

/// The tags of `set`, and each one's index by its slot.
fn tags_of(set: &TagSet) -> (Vec<Tag>, HashMap<usize, usize>) {
    let mut tags = Vec::new();
    let mut slots = HashMap::new();
    for (slot, entry) in set.slots.iter().enumerate() {
        let Some(tag) = &entry.tag else { continue };
        let key = TagKey::new(tag.group, entry.name.as_deref().unwrap_or_default());
        slots.insert(slot, tags.len());
        tags.push(Tag { key, metadata: 0, names: Vec::new() });
    }
    (tags, slots)
}

fn pieces_of(set: &TagSet) -> Vec<Piece> {
    let mut seen = HashSet::new();
    let mut pieces: Vec<Piece> = set
        .raw
        .iter()
        .map(|raw| Piece {
            bytes: raw.bytes.len() as u64,
            align: raw.align,
            hash: Sha256::of(&raw.bytes),
            repeated: repeated(&raw.bytes, &mut seen),
            owners: Vec::new(),
            low_detail: false,
            held: Vec::new(),
        })
        .collect();
    if let Some(RawId(at)) = set.low_detail {
        pieces[at].low_detail = true;
    }
    pieces
}

/// The bytes of `raw` in runs already in `seen`, to which it adds its own.
fn repeated(raw: &[u8], seen: &mut HashSet<u64>) -> u64 {
    let mut bytes = 0;
    for run in raw.chunks_exact(GRAIN) {
        if run.iter().all(|b| *b == run[0]) {
            continue;
        }
        let mut hasher = DefaultHasher::new();
        run.hash(&mut hasher);
        if !seen.insert(hasher.finish()) {
            bytes += GRAIN as u64;
        }
    }
    bytes
}

/// What a tag's blocks name, by slot and by raw resource.
#[derive(Default)]
struct Named {
    tags: BTreeSet<usize>,
    raws: BTreeSet<usize>,
}

impl Named {
    fn tag(&mut self, id: TagId) {
        if id == TagId::NULL {
            return;
        }
        self.tags.insert(id.index());
    }

    fn walk(&mut self, block: &Block) {
        for fixup in &block.fixups {
            match &fixup.kind {
                FixupKind::Block { child, .. } | FixupKind::Data(child) | FixupKind::Pointer(child) => self.walk(child),
                FixupKind::TagRef(id) | FixupKind::TagId(id) => self.tag(*id),
                FixupKind::Raw(RawRef::Local(raw)) => {
                    self.raws.insert(raw.0);
                }
                _ => {}
            }
        }
    }
}

/// Lays `set` out with its raw resources emptied: the whole file's numbers,
/// each slot's bytes of metadata, and the bytes taken out.
fn lay(set: &mut TagSet) -> map::Result<(Laid, Vec<u64>, Vec<Vec<u8>>)> {
    set.check_file_size = false;
    set.check_tag_memory = false;
    let raw_end = end_of(set.raw.iter().map(|r| (r.bytes.len() as u64, r.align)));
    let empty_end = end_of(set.raw.iter().map(|r| (0, r.align)));
    let raws = set.raw.iter_mut().map(|raw| std::mem::take(&mut raw.bytes)).collect();
    // The structures start on a page and all after them on a sector, so the
    // rest of the file is as long wherever the raws end.
    let boundary = if set.bsps.is_empty() { SECTOR } else { u64::from(PAGE) };
    let (_, layout) = set.build()?;
    let rest = u64::from(layout.file_size) - empty_end.next_multiple_of(boundary);
    let laid = Laid {
        total: raw_end.next_multiple_of(boundary) + rest,
        raw_end,
        structures: layout.bsps.iter().map(|&(_, size)| u64::from(size)).collect(),
        metadata: u64::from(layout.metadata_size),
        memory: u64::from(layout.memory_size),
        memory_limit: u64::from(map::writer::max_metadata_size(set.cache_type)?),
    };
    let structures: HashSet<usize> =
        set.bsps.iter().flat_map(|s| [Some(s.bsp), s.lightmap]).flatten().map(|id| id.index()).collect();
    let metadata = layout
        .tags
        .iter()
        .enumerate()
        .map(|(slot, &(_, size))| if structures.contains(&slot) { 0 } else { u64::from(size) })
        .collect();
    Ok((laid, metadata, raws))
}

/// Where raw resources of these lengths and alignments end in the file.
fn end_of(raws: impl Iterator<Item = (u64, u32)>) -> u64 {
    raws.fold(HEADER, |end, (bytes, align)| end.next_multiple_of(u64::from(align).max(SECTOR)) + bytes)
}

#[cfg(test)]
#[path = "size_tests.rs"]
mod tests;
