//! Exporting a cache for another engine: what this engine added to a map is
//! taken out, and the map is held to the target's bounds
//! (docs/formats/map/cache-targets.md).
//!
//! [`export`] works on a [`TagSet`], pinned or built, before it is laid out.
//! For [`CacheTarget::Xbox`] it:
//!
//! - removes every tag of a group retail lacks ([`map::target::is_retail_group`]:
//!   `clds`, `wrld`, a converter's store entries) and the group's record;
//! - nulls each reference to a removed tag: a tag-reference or datum fixup
//!   of a built tag, a `group, datum` pair in a pinned tag's bytes, and a
//!   mark-and-datum pair ([`MARKS`]) in either;
//! - removes the engine extension areas (`retail=` in the definitions,
//!   docs/formats/tags/tag-definitions.md, "Engine extensions"): a built
//!   root is cut back to its retail size, a pinned root has the area zeroed
//!   in place;
//! - drops what the removals left behind in a pinned map: the emptied
//!   slots at the end of the index, an index table an earlier build moved
//!   into the metadata, and the metadata pages after the last byte in use;
//! - sets retail's file size and tag-memory bounds on the set, and lists
//!   the scenario entry counts over retail's.
//!
//! [`export_map`] is the same on a map file's bytes: decompose, export, lay
//! out, read back.
use std::collections::{BTreeSet, HashMap};
use std::io::Cursor;

use map::build::{Block, BuildLayout, FixupKind, PinnedImage, TagPayload, TagSet};
use map::target::is_retail_group;
use map::limits::{OBJECT_TYPE_NAMES, PLACEMENT_BLOCKS};
use map::{CacheTarget, Error, FourCC, Map, Result, TagId};

use crate::defs::{Defs, EXTENSION_SIGNATURE, StructDef};

/// Words this engine's converters write before a datum, in a pair of words
/// retail leaves empty: the mark, then the datum of a tag of one of our
/// groups. When the tag goes, both words go back to zero.
///
/// `H1MV`: a converted object's Halo 1 movement entry at `obje +0xa4`
/// (`h1_contract::physics::entry::MARK`, docs/games/h1/physics.md, "Data
/// kept from Halo 1").
pub const MARKS: [u32; 1] = [u32::from_le_bytes(*b"H1MV")];

/// `scnr +0x120`: the netgame equipment block's count
/// ([`map::limits::Limits::netgame_equipment`]). The placement blocks are
/// [`map::limits::PLACEMENT_BLOCKS`] ([`map::limits::Limits::placements`]).
const NETGAME_EQUIPMENT_AT: usize = 0x120;

const PAGE: u32 = map::build::PAGE;

/// A tag, by what a person names it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TagName {
    pub group: FourCC,
    /// The tag's path; empty for a slot with no name.
    pub name: String,
}

impl std::fmt::Display for TagName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.name, self.group)
    }
}

/// A tag the export removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removed {
    pub tag: TagName,
    /// The metadata bytes it held.
    pub bytes: u64,
}

/// References from one tag to removed tags, nulled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cleared {
    /// The tag that held them; `None` for metadata no tag owns.
    pub from: Option<TagName>,
    /// The removed tag each named, in the order found.
    pub to: Vec<TagName>,
}

/// A word equal to a removed tag's datum, with neither its group nor a
/// mark before it: left as it was, since nothing says it is a reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suspect {
    pub from: Option<TagName>,
    /// Byte offset in the tag (or in the unowned range).
    pub offset: u32,
    pub to: TagName,
}

/// An engine extension area removed from a root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Area {
    pub tag: TagName,
    /// The area's bytes, from the retail size to the root's end.
    pub bytes: u32,
    /// Cut off (a built root) or zeroed in place (a pinned one, whose
    /// arrays keep their addresses).
    pub cut: bool,
}

/// What an export changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub target: CacheTarget,
    /// Tags of groups the target lacks.
    pub removed: Vec<Removed>,
    /// Those groups, whose records left the group table.
    pub groups: Vec<FourCC>,
    /// References to the removed tags.
    pub cleared: Vec<Cleared>,
    /// Words that may be references to them, left alone.
    pub suspect: Vec<Suspect>,
    /// Engine extension areas.
    pub areas: Vec<Area>,
    /// Index-table bytes an earlier build left in the metadata, dropped.
    pub stale_index: u32,
    /// Metadata bytes given back after the last byte in use.
    pub freed: u32,
    /// What the target cannot run as it stands, each a sentence. A map
    /// with any is not written.
    pub refused: Vec<String>,
}

impl Report {
    fn new(target: CacheTarget) -> Self {
        Self {
            target,
            removed: Vec::new(),
            groups: Vec::new(),
            cleared: Vec::new(),
            suspect: Vec::new(),
            areas: Vec::new(),
            stale_index: 0,
            freed: 0,
            refused: Vec::new(),
        }
    }

    /// Whether the export changed nothing in the map's tags.
    pub fn is_clean(&self) -> bool {
        self.removed.is_empty() && self.groups.is_empty() && self.cleared.is_empty() && self.areas.is_empty()
    }
}

/// Make `set` a cache for `target`. [`CacheTarget::Port`] changes nothing;
/// [`CacheTarget::Xbox`] takes out what retail lacks (the module's list)
/// and sets retail's bounds; [`CacheTarget::Vista`] and [`CacheTarget::Mcc`]
/// are refused: a Vista/MCC cache is another container, which `vista_mcc_tags::export`
/// writes from tags, not from a set.
pub fn export(set: &mut TagSet, target: CacheTarget) -> Result<Report> {
    let mut report = Report::new(target);
    match target {
        CacheTarget::Port => return Ok(report),
        CacheTarget::Vista | CacheTarget::Mcc => return Err(Error::Unsupported(VISTA_MCC_REFUSAL.into())),
        CacheTarget::Xbox => {}
    }
    let gone = remove_tags(set, &mut report)?;
    drop_stale_index(set, &mut report);
    clear_references(set, &gone, &mut report)?;
    let groups: BTreeSet<FourCC> = set
        .groups
        .iter()
        .map(|g| g.class)
        .filter(|c| !is_retail_group(*c))
        .collect();
    set.groups.retain(|g| is_retail_group(g.class));
    report.groups = groups.into_iter().collect();
    remove_areas(set, &mut report);
    give_back_metadata(set, &mut report);
    set.file_size_limit = Some(target.file_size_limit(set.cache_type)?);
    set.metadata_limit = Some(target.metadata_limit(set.cache_type)?);
    for c in counts(set, target).into_iter().filter(|c| c.count > c.most) {
        let (n, most, label) = (c.count, c.most, target.label());
        report.refused.push(match c.object_type {
            None => format!("the scenario has {n} netgame equipment entries; {label} keeps state for {most}"),
            Some(t) => {
                format!("the scenario has {n} {} placements; {label} places {most}", OBJECT_TYPE_NAMES[t])
            }
        });
    }
    let names = block_count(set, map::scenario_layout::OBJECT_NAMES as usize).unwrap_or(0) as usize;
    let most = target.limits().object_names;
    if names > most {
        report.refused.push(format!("the scenario has {names} object names; {} has a place for {most}", target.label()));
    }
    Ok(report)
}

/// How many entries of one kind the scenario has, and the most the target
/// keeps state for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Count {
    /// The placements of an object type, by its index in
    /// [`OBJECT_TYPE_NAMES`]; `None` for the netgame equipment.
    pub object_type: Option<usize>,
    pub count: usize,
    pub most: usize,
}

/// What of the scenario of `set` the target has a bound for: the netgame
/// equipment, then each placement block, in the object types' order.
pub fn counts(set: &TagSet, target: CacheTarget) -> Vec<Count> {
    let limits = target.limits();
    let placements =
        PLACEMENT_BLOCKS.iter().enumerate().filter_map(|(t, at)| Some((Some(t), (*at)?, limits.placements[t])));
    std::iter::once((None, NETGAME_EQUIPMENT_AT as u32, limits.netgame_equipment))
        .chain(placements)
        .filter_map(|(object_type, at, most)| {
            Some(Count { object_type, count: block_count(set, at as usize)? as usize, most })
        })
        .collect()
}

/// Why [`export`] refuses a Vista/MCC target.
pub const VISTA_MCC_REFUSAL: &str = "a Vista or MCC cache is another container with other tag layouts: \
    `vista_mcc_tags::export::to_vista_mcc_map` writes it from the map's tags \
    (docs/formats/map/cache-targets.md, \"Vista and MCC\")";

/// A map [`export_map`] wrote.
#[derive(Debug)]
pub struct Exported {
    pub bytes: Vec<u8>,
    pub report: Report,
    /// The builder's layout; `None` when the bytes are the source's own
    /// ([`CacheTarget::Port`]).
    pub layout: Option<BuildLayout>,
}

/// [`export`] on a map file's bytes. For [`CacheTarget::Port`] the bytes
/// come back as they are, records after the map's end included, once the
/// map reads and its checksum holds. For [`CacheTarget::Xbox`] the map is
/// decomposed, exported, laid out again and read back; a report with a
/// refusal is an error naming each.
pub fn export_map(source: &[u8], target: CacheTarget) -> Result<Exported> {
    let mut map = Map::from_reader(Cursor::new(source))?;
    map.validate_checksum()?;
    if target == CacheTarget::Port {
        return Ok(Exported { bytes: source.to_vec(), report: Report::new(target), layout: None });
    }
    let mut set = TagSet::from_map(&mut map)?;
    let report = export(&mut set, target)?;
    if !report.refused.is_empty() {
        return Err(Error::Unsupported(report.refused.join("; ")));
    }
    let (bytes, layout) = set.build()?;
    let mut back = Map::from_reader(Cursor::new(&bytes[..]))?;
    back.validate_checksum()?;
    if let Some(t) = back.tags().iter().find(|t| !is_retail_group(t.group)) {
        return Err(Error::Unsupported(format!("the exported map still holds a {} tag", t.group)));
    }
    Ok(Exported { bytes, report, layout: Some(layout) })
}

/// What [`export`] would do to the map in `source`, nothing written:
/// the report, refusals included.
pub fn survey_map(source: &[u8], target: CacheTarget) -> Result<Report> {
    let mut map = Map::from_reader(Cursor::new(source))?;
    let mut set = TagSet::from_map_streamed(&mut map)?;
    export(&mut set, target)
}

fn name_of(set: &TagSet, id: TagId, group: FourCC) -> TagName {
    let name = set.slots.get(id.index()).and_then(|s| s.name.clone()).unwrap_or_default();
    TagName { group, name }
}

/// Take every tag of a non-retail group out of its slot, with the aliases
/// that share its bytes. Returns the removed datums and their names.
fn remove_tags(set: &mut TagSet, report: &mut Report) -> Result<HashMap<u32, TagName>> {
    let mut gone: HashMap<u32, TagName> = HashMap::new();
    for slot in &set.slots {
        if let Some(t) = &slot.tag
            && !is_retail_group(t.group)
        {
            gone.insert(t.id.0, name_of(set, t.id, t.group));
        }
    }
    loop {
        let more: Vec<(TagId, FourCC)> = set
            .slots
            .iter()
            .filter_map(|s| s.tag.as_ref())
            .filter(|t| !gone.contains_key(&t.id.0))
            .filter(|t| matches!(&t.payload, TagPayload::Alias { tag, .. } if gone.contains_key(&tag.0)))
            .map(|t| (t.id, t.group))
            .collect();
        if more.is_empty() {
            break;
        }
        for (id, group) in more {
            gone.insert(id.0, name_of(set, id, group));
        }
    }
    if gone.contains_key(&set.scenario.0) || gone.contains_key(&set.globals.0) {
        return Err(Error::Invalid("the scenario or the globals is of a group retail lacks"));
    }
    if set.bsps.iter().any(|s| gone.contains_key(&s.bsp.0) || s.lightmap.is_some_and(|l| gone.contains_key(&l.0))) {
        return Err(Error::Invalid("a BSP region holds a tag of a group retail lacks"));
    }
    let mut emptied = BTreeSet::new();
    for (i, slot) in set.slots.iter_mut().enumerate() {
        let Some(t) = &slot.tag else { continue };
        let Some(name) = gone.get(&t.id.0) else { continue };
        let bytes = match &t.payload {
            TagPayload::Pinned { bytes, .. } => bytes.len() as u64,
            TagPayload::Built(b) => b.tree_len(),
            TagPayload::Empty | TagPayload::Alias { .. } => 0,
        };
        report.removed.push(Removed { tag: name.clone(), bytes });
        slot.tag = None;
        slot.name = None;
        emptied.insert(i);
    }
    // The emptied slots at the end of the index go: no datum names them now.
    while set.slots.last().is_some_and(|s| s.tag.is_none()) && emptied.contains(&(set.slots.len() - 1)) {
        set.slots.pop();
    }
    Ok(gone)
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Null the references to `gone` in every tag left and in the metadata no
/// tag owns.
fn clear_references(set: &mut TagSet, gone: &HashMap<u32, TagName>, report: &mut Report) -> Result<()> {
    if gone.is_empty() {
        return Ok(());
    }
    let names: Vec<Option<TagName>> = set
        .slots
        .iter()
        .map(|s| {
            s.tag.as_ref().map(|t| TagName { group: t.group, name: s.name.clone().unwrap_or_default() })
        })
        .collect();
    for (slot, from) in set.slots.iter_mut().zip(names) {
        let Some(t) = &mut slot.tag else { continue };
        let mut to = Vec::new();
        match &mut t.payload {
            TagPayload::Built(block) => clear_block(block, gone, &mut to)?,
            TagPayload::Pinned { bytes, .. } => clear_bytes(bytes, gone, &from, &mut to, &mut report.suspect),
            TagPayload::Empty | TagPayload::Alias { .. } => {}
        }
        if !to.is_empty() {
            report.cleared.push(Cleared { from, to });
        }
    }
    if let Some(p) = &mut set.pinned {
        let mut to = Vec::new();
        for (_, bytes) in &mut p.unowned {
            clear_bytes(bytes, gone, &None, &mut to, &mut report.suspect);
        }
        if !to.is_empty() {
            report.cleared.push(Cleared { from: None, to });
        }
    }
    Ok(())
}

/// A built tree: each tag-reference or datum fixup naming a removed tag
/// becomes null, and a datum fixup after a mark becomes two zero words.
fn clear_block(block: &mut Block, gone: &HashMap<u32, TagName>, to: &mut Vec<TagName>) -> Result<()> {
    let mut marked = Vec::new();
    for f in &mut block.fixups {
        match &mut f.kind {
            FixupKind::TagRef(id) => {
                if let Some(name) = gone.get(&id.0) {
                    to.push(name.clone());
                    *id = TagId::NULL;
                }
            }
            FixupKind::TagId(id) => {
                if let Some(name) = gone.get(&id.0) {
                    to.push(name.clone());
                    *id = TagId::NULL;
                    let at = f.offset as usize;
                    if at >= 4 && MARKS.contains(&word(&block.bytes, at - 4)) {
                        marked.push(f.offset);
                    }
                }
            }
            FixupKind::TagOffset { tag, .. } => {
                if gone.contains_key(&tag.0) {
                    return Err(Error::Invalid("a kept tag has an array inside a removed tag"));
                }
            }
            FixupKind::Block { child, .. } | FixupKind::Data(child) | FixupKind::Pointer(child) => {
                clear_block(child, gone, to)?;
            }
            FixupKind::StringId(_) | FixupKind::Raw(_) | FixupKind::Bsp { .. } => {}
        }
    }
    for at in marked {
        // A mark belongs to the fixup only when no other fixup writes it.
        if block.fixups.iter().any(|f| f.offset + f.kind.width() > at - 4 && f.offset < at) {
            continue;
        }
        block.fixups.retain(|f| f.offset != at);
        block.bytes[at as usize - 4..at as usize + 4].fill(0);
    }
    // A mark and a datum written as plain bytes.
    clear_marks(&mut block.bytes, gone, to);
    Ok(())
}

/// Mark-and-datum pairs in plain bytes: both words go to zero.
fn clear_marks(bytes: &mut [u8], gone: &HashMap<u32, TagName>, to: &mut Vec<TagName>) {
    let mut at = 0;
    while at + 8 <= bytes.len() {
        if MARKS.contains(&word(bytes, at))
            && let Some(name) = gone.get(&word(bytes, at + 4))
        {
            to.push(name.clone());
            bytes[at..at + 8].fill(0);
            at += 8;
        } else {
            at += 1;
        }
    }
}

/// A pinned tag's bytes: a removed tag's datum after its own group is a
/// tag reference, and becomes null; after a mark it and the mark become
/// zero; alone at a 4-byte boundary it is only listed.
fn clear_bytes(
    bytes: &mut [u8],
    gone: &HashMap<u32, TagName>,
    from: &Option<TagName>,
    to: &mut Vec<TagName>,
    suspect: &mut Vec<Suspect>,
) {
    let mut at = 0;
    while at + 4 <= bytes.len() {
        let Some(name) = gone.get(&word(bytes, at)) else {
            at += 1;
            continue;
        };
        let before = (at >= 4).then(|| word(bytes, at - 4));
        if before == Some(name.group.as_u32()) {
            bytes[at - 4..at + 4].fill(0xff);
            to.push(name.clone());
        } else if before.is_some_and(|w| MARKS.contains(&w)) {
            bytes[at - 4..at + 4].fill(0);
            to.push(name.clone());
        } else if at % 4 == 0 {
            suspect.push(Suspect { from: from.clone(), offset: at as u32, to: name.clone() });
        }
        at += 4;
    }
}

/// Where a root's extension areas end, given its bytes: Halo 1's root runs
/// to the definition's size with the signature at `h1`, Halo 3's to `h1`
/// (the size without one) with the signature at `retail`. A map carries no
/// format table (docs/formats/tags/source-formats.md), so a root is
/// told by its signature word, the one use of it.
fn area_end(def: &StructDef, root: &[u8]) -> Option<u32> {
    let r = def.retail?;
    let signed = |at: u32, end: u32| {
        root.len() >= end as usize && word(root, at as usize) == EXTENSION_SIGNATURE
    };
    if let Some(h) = def.h1
        && signed(h, def.size)
    {
        return Some(def.size);
    }
    let end = def.h1.unwrap_or(def.size);
    (def.h1.is_none_or(|h| h > r) && signed(r, end)).then_some(end)
}

/// Remove the engine extension areas ([`area_end`]). A built root that ends
/// with its area is cut back to the retail size, with the area's fixups; a
/// pinned root, or a built tag kept as one block in its source layout, has
/// the area zeroed where it lies, since its arrays follow it.
fn remove_areas(set: &mut TagSet, report: &mut Report) {
    let defs = Defs::builtin();
    for slot in &mut set.slots {
        let Some(t) = &mut slot.tag else { continue };
        let Some(def) = defs.group(t.group) else { continue };
        let Some(r) = def.retail else { continue };
        let tag = TagName { group: t.group, name: slot.name.clone().unwrap_or_default() };
        match &mut t.payload {
            TagPayload::Built(root) => {
                let Some(end) = area_end(def, &root.bytes) else { continue };
                let cut = root.bytes.len() == end as usize;
                root.fixups.retain(|f| f.offset + f.kind.width() <= r || f.offset >= end);
                if cut {
                    root.bytes.truncate(r as usize);
                } else {
                    root.bytes[r as usize..end as usize].fill(0);
                }
                report.areas.push(Area { tag, bytes: end - r, cut });
            }
            TagPayload::Pinned { bytes, .. } => {
                if let Some(end) = area_end(def, bytes) {
                    bytes[r as usize..end as usize].fill(0);
                    report.areas.push(Area { tag, bytes: end - r, cut: false });
                }
            }
            _ => {}
        }
    }
}

/// Zero `lo..hi` (addresses) in the unowned ranges, then drop the zero
/// bytes at each range's ends. Returns how many nonzero bytes went.
fn zero_unowned(p: &mut PinnedImage, lo: u64, hi: u64) -> u32 {
    let mut dropped = 0;
    for (at, bytes) in &mut p.unowned {
        let (a, b) = (u64::from(*at), u64::from(*at) + bytes.len() as u64);
        let (from, to) = (lo.max(a), hi.min(b));
        if from < to {
            let range = &mut bytes[(from - a) as usize..(to - a) as usize];
            dropped += range.iter().filter(|b| **b != 0).count() as u32;
            range.fill(0);
        }
    }
    for (at, bytes) in &mut p.unowned {
        let keep = bytes.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
        bytes.truncate(keep);
        let lead = bytes.iter().position(|b| *b != 0).unwrap_or(bytes.len());
        bytes.drain(..lead);
        *at += lead as u32;
    }
    p.unowned.retain(|(_, bytes)| !bytes.is_empty());
    dropped
}

/// The index tables an earlier build moved into a pinned map's metadata go:
/// the builder writes the index anew, in the index region when it fits
/// there. They go before the references are looked for, since an entry is
/// a group and a datum, as a tag reference is.
fn drop_stale_index(set: &mut TagSet, report: &mut Report) {
    let Some(p) = &mut set.pinned else { return };
    if p.index.len() >= 0x20 {
        let base = u64::from(p.metadata_base);
        let (groups_at, groups) = (u64::from(word(&p.index, 0)), u64::from(word(&p.index, 4)));
        let (entries_at, entries) = (u64::from(word(&p.index, 8)), u64::from(word(&p.index, 0x18)));
        for (at, len) in [(groups_at, 12 * groups), (entries_at, 16 * entries)] {
            if at >= base {
                report.stale_index += zero_unowned(p, at, at + len);
            }
        }
    }
}

/// A pinned map's metadata ends on the page after its last byte in use.
fn give_back_metadata(set: &mut TagSet, report: &mut Report) {
    let Some(p) = &mut set.pinned else { return };
    let base = p.metadata_base;
    let mut end = p.unowned.iter().map(|(at, b)| at - base + b.len() as u32).max().unwrap_or(0);
    for slot in &set.slots {
        if let Some(t) = &slot.tag
            && let TagPayload::Pinned { address, bytes } = &t.payload
        {
            end = end.max(address - base + bytes.len() as u32);
        }
    }
    let size = end.div_ceil(PAGE) * PAGE;
    if size < p.metadata_size {
        report.freed = p.metadata_size - size;
        p.metadata_size = size;
    }
}

/// The count of the scenario block whose `(count, address)` pair is at
/// `at` in its root, when the scenario has its root in the set.
fn block_count(set: &TagSet, at: usize) -> Option<u32> {
    match &set.tag(set.scenario)?.payload {
        TagPayload::Pinned { bytes, .. } => {
            (bytes.len() >= at + 4).then(|| word(bytes, at))
        }
        TagPayload::Built(root) => root.fixups.iter().find_map(|f| match &f.kind {
            FixupKind::Block { count, .. } if f.offset as usize == at => Some(*count),
            FixupKind::TagOffset { count, .. } if f.offset as usize == at => Some(*count),
            _ => None,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
