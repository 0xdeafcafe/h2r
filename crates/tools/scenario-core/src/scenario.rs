//! The scenario's placement blocks, read once from a map and kept as raw
//! element bytes. Typed access goes through [`crate::layout`]; edits change
//! only the bytes of the field they name, and [`Scenario::patches`] turns
//! the difference from the source into fixed-size tag patches.
pub(crate) use tags::bytes::u32_at;
use tags::bytes::f32_at;
use crate::layout::{self, BlockDef, BlockKind, FieldDef, FieldType, Role};
use crate::volumes::{self, Frame, VolumeBlock, VolumeKind, Volumes};
use crate::{Error, Result};
use map::{FourCC, Map, TagId};
use std::collections::HashMap;
use std::io::{Read, Seek};
use std::sync::atomic::{AtomicU64, Ordering};

mod cameras;
pub mod data;
pub mod devices;
#[cfg(test)]
mod devices_tests;
pub mod flag_rules;
pub mod flocks;
pub mod fog;
pub mod ground;
pub mod level;
mod level_encounters;
#[cfg(test)]
mod level_tests;
pub mod names;
#[cfg(test)]
mod names_tests;
pub mod object_ids;
pub mod palette;
pub mod plants;
pub mod play_tags;
mod recordings;
#[cfg(test)]
mod palette_tests;

/// The `scnr` root is at least this long: the furthest block pair this crate
/// reads is crates' palette at `+0x330`.
const ROOT: u32 = 0x338;

/// The compiled script syntax nodes' block pair. Script atoms name
/// trigger volumes by index; the editor does not read the atoms' types, so
/// a map with any node keeps its source volumes in their slots.
const SCRIPT_NODES: usize = 0x238;

/// An 8-byte tag reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TagRef {
    pub group: FourCC,
    pub id: TagId,
}
impl TagRef {
    pub const NONE: Self = Self {
        group: FourCC([0xff; 4]),
        id: TagId::NULL,
    };
    pub fn is_none(self) -> bool {
        self.id == TagId::NULL
    }
    pub(crate) fn decode(b: &[u8]) -> Self {
        Self {
            group: FourCC::from_u32(u32_at(b, 0)),
            id: TagId(u32_at(b, 4)),
        }
    }
    pub(crate) fn encode(self) -> [u8; 8] {
        let mut out = [0; 8];
        out[..4].copy_from_slice(&self.group.as_u32().to_le_bytes());
        out[4..].copy_from_slice(&self.id.0.to_le_bytes());
        out
    }
}

/// A typed field value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Int(i64),
    Float(f32),
    Vec3([f32; 3]),
    Tag(TagRef),
}
impl Value {
    pub fn as_vec3(self) -> Option<[f32; 3]> {
        match self {
            Self::Vec3(v) => Some(v),
            _ => None,
        }
    }
    pub fn as_f32(self) -> Option<f32> {
        match self {
            Self::Float(v) => Some(v),
            _ => None,
        }
    }
    pub fn as_int(self) -> Option<i64> {
        match self {
            Self::Int(v) => Some(v),
            _ => None,
        }
    }
}

/// One tag in the map's index, for labels and reference validation.
#[derive(Clone, Debug)]
pub struct TagInfo {
    pub group: FourCC,
    pub name: Option<String>,
}

// Layout identities also distinguish divergent edits to cloned scenarios.
fn next_layout_rev() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LayoutChange {
    before: u64,
    after: u64,
}

/// Identity of an entry within its document and block. A swap-removal changes
/// the last entry's index without changing which placement it represents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlacementId {
    Source(usize),
    /// The layout revision created by the append. Redo reuses the same revision.
    Added(u64),
}

/// One placement block.
#[derive(Clone, Debug)]
pub struct Block {
    pub def: &'static BlockDef,
    /// Virtual address of element 0 in the source (0 when it was empty).
    pub address: u32,
    entries: Vec<Vec<u8>>,
    original: Vec<Vec<u8>>,
    ids: Vec<PlacementId>,
    layout_rev: u64,
    // unadd takes bytes, so it needs the parent of each consecutive append.
    // A removal carries this trail in its undo receipt.
    before_appends: Vec<u64>,
    /// The palette's tag references, when the block has a palette.
    /// It only grows ([`Scenario::palette_slot`]).
    pub palette: Vec<TagRef>,
    /// The source's palette entries, whole.
    palette_rows: Vec<Vec<u8>>,
}
impl Block {
    /// Identity of the block's ordered placement slots. Zero names the source
    /// layout. Field edits preserve it and undo restores the prior identity.
    pub fn layout_rev(&self) -> u64 {
        self.layout_rev
    }
    fn change_layout(&mut self, replay: Option<LayoutChange>) -> LayoutChange {
        let before = self.layout_rev;
        // Redo can reuse an identity only when it starts from its parent.
        let after = replay
            .filter(|change| change.before == before)
            .map_or_else(next_layout_rev, |change| change.after);
        self.layout_rev = after;
        LayoutChange { before, after }
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    /// Current bytes of an element (including every unknown byte).
    pub fn entry(&self, index: usize) -> Option<&[u8]> {
        self.entries.get(index).map(Vec::as_slice)
    }
    pub fn placement_id(&self, index: usize) -> Option<PlacementId> {
        self.ids.get(index).copied()
    }
    pub fn source_entries(&self) -> &[Vec<u8>] {
        &self.original
    }
    /// Decode a field supplied by the game's conditional write reply.
    pub fn field_value(&self, index: usize, field: &FieldDef, bytes: &[u8]) -> Option<Value> {
        let mut entry = self.entry(index)?.to_vec();
        if bytes.len() != field.ty.size() as usize {
            return None;
        }
        let at = field.offset as usize;
        entry.get_mut(at..at + bytes.len())?.copy_from_slice(bytes);
        Some(read_field(&entry, field))
    }
    /// Elements the source block holds: up to this many fit in place.
    pub fn capacity(&self) -> usize {
        self.original.len()
    }
}

/// What a save writes for the current scenario.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// Fixed-size replacements `(ordinary metadata virtual address, bytes)`,
    /// one per contiguous run of changed bytes: element bytes in place, and
    /// the root count of a block that shrank or grew back within its source
    /// size.
    pub patches: Vec<(u32, Vec<u8>)>,
    /// Fixed-size replacements in structure BSP regions.
    pub bsp_patches: Vec<BspPatch>,
    /// Blocks that outgrew their source: written as a new copy appended to
    /// the metadata, then the root's `(count, address)` pointed at it.
    pub grown: Vec<Grown>,
    /// Other tags' blocks that outgrew their source (the tag editor's),
    /// and the scenario's volume blocks that did, written the same way.
    pub tag_grown: Vec<TagGrown>,
    /// String IDs to add after the map's own, in order (the tag editor's).
    pub strings: Vec<String>,
    /// Fixed-size replacements inside local raw blocks (the Modeling
    /// tool's in-place geometry writes).
    pub raw_patches: Vec<RawPatch>,
    /// New raw blocks (the Modeling tool's grown sections), each with the
    /// tag word that takes its raw pointer.
    pub raw_appends: Vec<RawAppend>,
    /// They hold geometry of the disc's ([`GeometryChanges::from_disc`]).
    pub from_disc: bool,
    /// The Modeling tool's grown tag blocks (a structure's level collision
    /// with a solid added), each appended to the metadata with its pair,
    /// in the ordinary metadata or a BSP region, pointed at the copy.
    pub geometry_grown: Vec<GeometryGrown>,
    /// Tags written whole to a new place (the Textures tool's bitmaps that
    /// gained images or sequences), each with the raw blocks its words
    /// point at.
    pub tag_moves: Vec<TagMove>,
    /// Why the Modeling tool's edits cannot be saved, when they cannot: a
    /// save is then refused whole, before anything is written.
    pub geometry_refusal: Option<String>,
    /// The same for the Textures tool's edits.
    pub bitmap_refusal: Option<String>,
    /// The same for the Sound window's mouth curve edits.
    pub sound_refusal: Option<String>,
    /// The same for a placement of a tag the map does not hold yet
    /// ([`Scenario::expect_tag`]).
    pub level_refusal: Option<String>,
    /// Top blocks with more elements than their source, written whole
    /// with their nested blocks (the encounter editor's squads and zones).
    pub tree_grown: Vec<TreeGrown>,
    /// The areas record (`game_markers::record`) the map would carry,
    /// when the areas differ from the ones it was opened with (empty when
    /// they were all taken off); none otherwise. A save appends it to the map's tail
    /// ([`Scenario::area_record`]).
    pub areas: Option<Vec<u8>>,
}
impl Changes {
    /// What a save appends to the ordinary metadata for these changes, a
    /// copy of every grown block and moved tag, rounded up to the page the
    /// writer pads to (`map::writer`'s growth step).
    pub fn appended_bytes(&self) -> u32 {
        // Each piece is aligned in the metadata: count up to 0x1000 of slack
        // for the larger alignments, 16 for the usual.
        let piece = |len: usize| len + 16;
        let sum: usize = self.grown.iter().map(|g| piece(g.bytes.len())).sum::<usize>()
            + self.tag_grown.iter().map(|g| piece(g.bytes.len())).sum::<usize>()
            + self.tree_grown.iter().map(|g| piece(g.bytes.len())).sum::<usize>()
            + self.geometry_grown.iter().map(|g| piece(g.bytes.len()) + g.align as usize).sum::<usize>()
            + self.tag_moves.iter().map(|m| piece(m.bytes.len())).sum::<usize>()
            + self.strings.iter().map(|s| s.len() + 1).sum::<usize>();
        if sum == 0 {
            return 0;
        }
        u32::try_from(sum.div_ceil(0x1000) * 0x1000).unwrap_or(u32::MAX)
    }
    pub fn is_empty(&self) -> bool {
        self.patches.is_empty()
            && self.bsp_patches.is_empty()
            && self.grown.is_empty()
            && self.tag_grown.is_empty()
            && self.tree_grown.is_empty()
            && self.strings.is_empty()
            && self.raw_patches.is_empty()
            && self.raw_appends.is_empty()
            && self.geometry_grown.is_empty()
            && self.tag_moves.is_empty()
            && self.geometry_refusal.is_none()
            && self.bitmap_refusal.is_none()
            && self.sound_refusal.is_none()
            && self.level_refusal.is_none()
            && self.areas.is_none()
    }
}

/// A fixed-size replacement inside a raw data block of the map
/// (`map::MapEditor::patch_raw`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawPatch {
    pub block: map::RawPointer,
    pub block_size: u32,
    /// Offset of the first byte in the block.
    pub offset: u32,
    pub bytes: Vec<u8>,
}

/// New raw data for the map (`map::MapEditor::append_raw`) and the tag
/// word that takes its raw pointer: a grown section's block, whose block
/// info `+0` is the word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawAppend {
    pub bytes: Vec<u8>,
    /// Alignment in the file, a power of two up to 0x1000.
    pub align: u32,
    /// Where the pointer word is: the ordinary metadata (`None`) or a BSP
    /// region.
    pub pointer_space: Option<map::AddressSpace>,
    pub pointer_address: u32,
}

/// A tag written whole to the end of the metadata, its index entry
/// pointed at the copy (`map::MapEditor::move_tag`); the old bytes stay as
/// dead data. A bitmap that gained images or sequences
/// (`tags::bitmap_grow`, docs/tools/mesh-edit/modeling.md, "Adding images").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagMove {
    pub tag: map::TagId,
    /// The payload laid out from offset 0.
    pub bytes: Vec<u8>,
    /// Offsets of the words in `bytes` that hold an offset from the start
    /// (its block pointers): the copy's address is added to each.
    pub rebase: Vec<u32>,
    /// New raw blocks, each with the offset in `bytes` of the word that
    /// takes its raw pointer (an image's LOD pointer).
    pub raw: Vec<MovedRaw>,
}

/// A new raw block for a moved tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovedRaw {
    pub bytes: Vec<u8>,
    /// Alignment in the file, a power of two up to 0x1000.
    pub align: u32,
    /// Offset in [`TagMove::bytes`] of the pointer word.
    pub pointer: u32,
}

/// What the Modeling tool hands the save (docs/tools/mesh-edit/modeling-targets.md,
/// "The session and the save"): tag patches in the ordinary metadata and
/// BSP regions, raw block patches, new raw blocks, or the reason it cannot
/// be written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GeometryChanges {
    pub patches: Vec<(u32, Vec<u8>)>,
    pub bsp_patches: Vec<BspPatch>,
    pub raw_patches: Vec<RawPatch>,
    pub raw_appends: Vec<RawAppend>,
    pub grown: Vec<GeometryGrown>,
    /// Tags written whole to a new place (the Textures tool's grown
    /// bitmaps).
    pub moved: Vec<TagMove>,
    /// They hold the shape of a model of the game's where nobody changed it
    /// (`geometry_edit::Patches::from_disc`): the map they are written to
    /// gets the mark of what is built from the disc
    /// (`content::disc_mark::MARK`), and so has a patch made from it.
    pub from_disc: bool,
    pub refusal: Option<String>,
}

/// A Modeling tool block with more elements than its source had
/// (`geometry_edit::level_collision::GrownBlock`): appended to the
/// ordinary metadata (`map::MapEditor::append_metadata`), then its
/// `(count, address)` pair, which may lie in a BSP region, pointed there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeometryGrown {
    /// Where the pair is: the ordinary metadata (`None`) or a BSP region.
    pub pair_space: Option<map::AddressSpace>,
    pub pair: u32,
    pub count: u32,
    /// Every element, in order.
    pub bytes: Vec<u8>,
    /// Alignment in the metadata, a power of two up to 0x1000.
    pub align: u32,
}

/// A fixed-size replacement inside a structure BSP region.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BspPatch {
    /// The source region, whose file offset distinguishes BSPs at the same virtual address.
    pub space: map::AddressSpace,
    /// Starting virtual address in the region.
    pub address: u32,
    /// Replacement bytes, in file order.
    pub bytes: Vec<u8>,
}

/// A block of a tag other than the scenario with more elements than its
/// source had: appended to the metadata, then its `(count, address)` pair
/// pointed at the copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagGrown {
    /// Virtual address of the block's `(count, address)` pair.
    pub root: u32,
    pub count: u32,
    /// Every element, in order.
    pub bytes: Vec<u8>,
}

/// A block written whole to the end of the metadata with the blocks its
/// elements hold: `bytes` is the elements, then their nested blocks, and
/// each offset in `rebase` is a nested pair's address word, which holds
/// an offset into `bytes` until the save adds where the copy landed. The
/// pair at `root` is then pointed at the copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeGrown {
    pub root: u32,
    pub count: u32,
    pub bytes: Vec<u8>,
    pub rebase: Vec<u32>,
}

/// A block written to a new place because it has more elements than its
/// source had.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grown {
    pub kind: BlockKind,
    /// Virtual address of the block's `(count, address)` pair in the root.
    pub root: u32,
    pub count: u32,
    /// Every element, in order.
    pub bytes: Vec<u8>,
}

/// A removal, recorded so it can be undone exactly.
#[derive(Clone, Debug, PartialEq)]
pub struct Removed {
    pub kind: BlockKind,
    pub index: usize,
    /// The removed element's bytes.
    pub entry: Vec<u8>,
    /// Object names repointed by the removal: (name index, old placement
    /// index).
    pub renamed: Vec<(usize, i16)>,
    /// For a device group: what named the last one, which took this slot.
    pub regrouped: Vec<devices::GroupUse>,
    pub(crate) layout: LayoutChange,
    id: PlacementId,
    before_appends: Vec<u64>,
}

/// A volume block removal, recorded so it can be undone exactly.
#[derive(Clone, Debug, PartialEq)]
pub struct VolumeRemoved {
    pub kind: VolumeKind,
    pub index: usize,
    /// The removed element's bytes.
    pub entry: Vec<u8>,
    /// Kill triggers and BSP switches that named the moved last volume and
    /// now name its new slot: (kind, entry index, old volume index).
    pub repointed: Vec<(VolumeKind, usize, i16)>,
    /// The flocks before, when one stayed in the moved volume.
    pub flocks: Option<Vec<::content::creatures_doc::Flock>>,
}

/// The scenario object names block. Naming an object edits or appends an
/// entry ([`names`]), and a removal repoints the ones it moves.
#[derive(Clone, Debug, Default)]
pub struct Names {
    pub address: u32,
    entries: Vec<Vec<u8>>,
    original: Vec<Vec<u8>>,
}
impl Names {
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    /// (object type, placement index) of name `i`.
    pub fn target(&self, i: usize) -> Option<(i16, i16)> {
        let e = self.entries.get(i)?;
        let at = |o: usize| i16::from_le_bytes([e[o], e[o + 1]]);
        Some((
            at(layout::OBJECT_NAME_TYPE),
            at(layout::OBJECT_NAME_PLACEMENT),
        ))
    }
    /// The text of name `i` (its 32 bytes up to the first NUL), or `None`
    /// past the block or for bytes that are not UTF-8.
    pub fn name(&self, i: usize) -> Option<&str> {
        let e = self.entries.get(i)?;
        let text = &e[..e.len().min(32)];
        let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
        std::str::from_utf8(&text[..end]).ok()
    }
    fn set_placement(&mut self, i: usize, placement: i16) {
        let o = layout::OBJECT_NAME_PLACEMENT;
        self.entries[i][o..o + 2].copy_from_slice(&placement.to_le_bytes());
    }
}

/// Sets `held` to `next`, and moves `rev` on when that changes it.
fn replace<T: PartialEq>(held: &mut T, next: T, rev: &mut u64) {
    if *held != next {
        *held = next;
        *rev += 1;
    }
}

/// The scenario tag's placement blocks.
#[derive(Clone, Debug)]
pub struct Scenario {
    pub tag: TagId,
    /// Payload virtual address and size.
    pub address: u32,
    pub size: u32,
    pub blocks: Vec<Block>,
    /// Scenario object names ([`names`]).
    pub names: Names,
    /// Trigger volumes and what names them, decoded from
    /// [`Self::volume_block`] after every edit.
    pub volumes: Volumes,
    /// The trigger volume, kill trigger and BSP switch blocks' bytes, by
    /// [`VolumeKind`].
    volume_blocks: [VolumeBlock; 3],
    /// Each trigger volume name's text, by string ID: the map's own, and
    /// the ones given since ([`names`]).
    volume_names: HashMap<u32, String>,
    /// The map's string table, when the scenario was read from a map.
    strings: Option<std::sync::Arc<[Option<String>]>>,
    /// Volume names the map's table lacks, in the order they were given.
    /// A save adds the ones still used ([`Self::volume_rows`]).
    volume_strings: Vec<String>,
    /// Trigger volumes the map's compiled scripts name
    /// ([`Self::set_script_uses`]).
    script_volumes: Vec<usize>,
    /// Object name entries they name.
    script_objects: Vec<usize>,
    /// Device groups they name.
    script_groups: Vec<usize>,
    /// Why the volume blocks may not be edited, when they may not.
    volume_lock: Option<String>,
    /// The scenario has compiled script nodes (see [`SCRIPT_NODES`]).
    scripted: bool,
    pub tags: HashMap<TagId, TagInfo>,
    /// The tags of [`Self::tags`] the map does not hold: a build adds them
    /// ([`Self::expect_tag`]).
    expected: std::collections::BTreeSet<TagId>,
    /// What builds them for a play copy ([`Self::set_play_tags`]).
    play_tags: Option<play_tags::PlayTags>,
    /// The slots of the map's tag index, null ones too: tags added to a copy
    /// go after them.
    index_slots: u32,
    /// Patches to other tags' bytes (the tag editor's field edits, kept
    /// outside this tag): `(ordinary metadata virtual address, bytes)`,
    /// saved with the scenario's own. See [`Self::set_tag_patches`].
    tag_patches: Vec<(u32, Vec<u8>)>,
    bsp_patches: Vec<BspPatch>,
    /// Other tags' grown blocks. See [`Self::set_tag_grown`].
    tag_grown: Vec<TagGrown>,
    /// Other tags' grown blocks that hold blocks. See
    /// [`Self::set_tag_trees`].
    tag_trees: Vec<TreeGrown>,
    /// New string IDs. See [`Self::set_tag_strings`].
    tag_strings: Vec<String>,
    /// The recordings block's writes. See [`Self::set_recording_changes`].
    recording_patches: Vec<(u32, Vec<u8>)>,
    recording_grown: Vec<TagGrown>,
    /// The same as a level document says it. See [`Self::keep_recordings`].
    recording_doc: Option<content::level_doc::RecordingsDoc>,
    /// What the map calls its own recordings.
    recording_names: Vec<String>,
    /// The script tables' writes. See [`Self::set_script_changes`].
    script_patches: Vec<(u32, Vec<u8>)>,
    script_grown: Vec<TagGrown>,
    /// The same as a level document says it. See [`Self::keep_scripts`].
    script_doc: Option<content::level_doc::ScriptsDoc>,
    /// Whether the document does not say all of it.
    script_doc_short: bool,
    /// The cutscene blocks' writes. See [`Self::set_cinematic_changes`].
    cinematic_patches: Vec<(u32, Vec<u8>)>,
    /// The camera points they change, as the map has them.
    cameras: cameras::Cameras,
    /// The payload as read, for the source of a resized data reference.
    payload: std::sync::Arc<[u8]>,
    /// Resized data references: each one's whole current payload, by the
    /// virtual address of its `(size, address)` pair. See [`data`].
    data: std::collections::BTreeMap<u32, Vec<u8>>,
    /// The Modeling tool's writes. See [`Self::set_geometry_changes`].
    geometry: GeometryChanges,
    /// The Textures tool's writes, in the same shape. See
    /// [`Self::set_bitmap_changes`].
    bitmap: GeometryChanges,
    /// The Sound window's mouth curve writes (raw patches only). See
    /// [`Self::set_sound_changes`].
    sound: GeometryChanges,
    /// See [`Self::art_rev`].
    art_rev: u64,
    /// The area of each netgame flag that has one, by placement, so a
    /// swap-removal or an append moves nothing
    /// (docs/formats/game-markers/gametype-markers.md, "In the document"). Edited through
    /// [`Self::set_area`]; an entry whose flag is gone waits for its undo.
    areas: std::collections::BTreeMap<PlacementId, game_markers::Area>,
    /// The areas record the map was opened with, as it encodes now (empty
    /// when it had none): a save writes the areas again, and
    /// [`Changes::areas`] holds the record only when it differs from this.
    areas_loaded: Vec<u8>,
    /// The areas the map was opened with, by placement.
    areas_opened: std::collections::BTreeMap<PlacementId, game_markers::Area>,
    /// The ground label of each netgame flag that has one, by placement
    /// ([`ground`]).
    labels: std::collections::BTreeMap<PlacementId, ground::FlagLabel>,
    /// The number a level document gives each added placement, by the
    /// revision its [`PlacementId`] holds, and the next one ([`level`]).
    level_ids: std::collections::BTreeMap<u64, u32>,
    level_next: u32,
    /// The campaign encounter blocks ([`crate::encounters`]).
    encounters: crate::encounters::EncounterState,
    /// The plants laid on the level ([`plants`]).
    plants: ::content::plants_doc::Plants,
    /// The level's own fog ([`fog`]).
    fog: ::content::fog_doc::LevelFog,
    /// The level's flocks ([`flocks`]).
    flocks: flocks::FlockState,
    /// The spawn zones ([`crate::spawn_zones`]), read only.
    spawn_zones: crate::spawn_zones::SpawnZones,
}

impl Scenario {
    /// Read the map's scenario. Every block must fit, with its declared
    /// stride, either the scenario's own payload or (a block this editor
    /// grew) ordinary metadata no tag owns; otherwise nothing is
    /// returned.
    pub fn read<R: Read + Seek>(map: &mut Map<R>) -> Result<Self> {
        let tag = map
            .scenario()
            .ok_or(Error::Invalid("map has no scenario"))?;
        let id = tag.id;
        let loc = tag
            .location
            .ok_or(Error::Invalid("scenario has no payload"))?;
        let bytes = map.read_tag_bytes(id)?;
        let tags = map
            .tags()
            .iter()
            .map(|t| {
                (
                    t.id,
                    TagInfo {
                        group: t.group,
                        name: t.name.clone(),
                    },
                )
            })
            .collect();
        // Outside its own payload, a block may only live in ordinary
        // metadata no tag owns: where `MapEditor::append_metadata` puts a
        // grown block, which tags added by a later rebuild (`map::build`)
        // may follow.
        let space = map.metadata_space();
        let tag_ranges: Vec<(u64, u64)> = map
            .tags()
            .iter()
            .filter_map(|t| t.location)
            .filter(|l| Some(l.space) == space)
            .map(|l| {
                (
                    u64::from(l.address),
                    u64::from(l.address) + u64::from(l.size),
                )
            })
            .collect();
        let mut fetch = |address: u32, size: u32| -> Result<Vec<u8>> {
            let (lo, hi) = (u64::from(address), u64::from(address) + u64::from(size));
            if tag_ranges.iter().any(|&(a, b)| lo < b && a < hi) {
                return Err(Error::Invalid("block inside another tag"));
            }
            let at = map.file_offset(address, size)?;
            Ok(map.read_file_range(at, size.into())?)
        };
        let mut scenario = Self::decode(id, loc.address, &bytes, tags, &mut fetch)?;
        scenario.volumes.resolve_names(map.strings());
        scenario.encounters.resolve_names(map.strings());
        scenario.spawn_zones.resolve_names(map.strings());
        scenario.flocks.resolve_names(map.strings());
        scenario.strings = Some(map.strings().into());
        scenario.index_slots = map.index_slots();
        scenario.volume_names = scenario
            .volumes
            .triggers
            .iter()
            .filter_map(|v| Some((v.name_id, v.name.clone()?)))
            .collect();
        Ok(scenario)
    }

    /// Decode from a payload whose first byte is at virtual `address`.
    /// `fetch(address, size)` reads blocks that lie outside the payload.
    pub fn decode(
        tag: TagId,
        address: u32,
        bytes: &[u8],
        tags: HashMap<TagId, TagInfo>,
        fetch: &mut dyn FnMut(u32, u32) -> Result<Vec<u8>>,
    ) -> Result<Self> {
        if bytes.len() < ROOT as usize {
            return Err(Error::Invalid("scenario root is too short"));
        }
        let size = u32::try_from(bytes.len()).map_err(|_| Error::Invalid("scenario too large"))?;
        let mut elements = |field: u32, stride: u32| -> Result<(u32, Vec<Vec<u8>>)> {
            let count = u32_at(bytes, field as usize);
            let pointer = u32_at(bytes, field as usize + 4);
            if count == 0 {
                return Ok((0, Vec::new()));
            }
            let len = u64::from(count) * u64::from(stride);
            let len32 =
                u32::try_from(len).map_err(|_| Error::Invalid("scenario block too large"))?;
            if pointer < address.saturating_add(ROOT) && address < pointer.saturating_add(len32) {
                return Err(Error::Invalid("scenario block overlaps the root"));
            }
            let inside = pointer
                .checked_sub(address)
                .filter(|&s| u64::from(s) + len <= u64::from(size));
            let data = match inside {
                Some(s) => bytes[s as usize..s as usize + len as usize].to_vec(),
                None if pointer >= address && pointer < address + size => {
                    return Err(Error::Invalid(
                        "scenario block runs past the scenario payload",
                    ));
                }
                None => fetch(pointer, len32).map_err(|_| {
                    Error::Invalid("scenario block outside the scenario and the metadata")
                })?,
            };
            let out = data
                .chunks_exact(stride as usize)
                .map(<[u8]>::to_vec)
                .collect();
            Ok((pointer, out))
        };
        let mut blocks = Vec::new();
        for def in layout::BLOCKS {
            let (start, entries) = elements(def.offset, def.stride)?;
            let palette_rows = match &def.palette {
                Some(p) => elements(p.offset, p.stride)?.1,
                None => Vec::new(),
            };
            blocks.push(Block {
                def,
                address: start,
                original: entries.clone(),
                ids: (0..entries.len()).map(PlacementId::Source).collect(),
                entries,
                layout_rev: 0,
                before_appends: Vec::new(),
                palette: palette_rows.iter().map(|e| TagRef::decode(e)).collect(),
                palette_rows,
            });
        }
        let (names_at, names_entries) = elements(layout::OBJECT_NAMES, layout::OBJECT_NAME_STRIDE)?;
        let names = Names {
            address: names_at,
            original: names_entries.clone(),
            entries: names_entries,
        };
        // A volume block that does not read leaves the volumes empty and
        // locked with the reason, and the placements still open.
        let read = VolumeKind::ALL.map(|kind| {
            let (offset, stride) = kind.block();
            elements(offset, stride)
        });
        let (volumes, volume_blocks, mut volume_lock) = match read {
            [Ok(t), Ok(k), Ok(w)] => {
                let volumes = Volumes::from_rows(&t.1, &k.1, &w.1);
                let blocks = [t, k, w].map(|(at, rows)| VolumeBlock::new(at, rows));
                (volumes, blocks, None)
            }
            [Err(e), ..] | [_, Err(e), _] | [.., Err(e)] => {
                let why = e.to_string();
                let lock = format!("the volume blocks do not read: {why}");
                (Volumes::failed(why), Default::default(), Some(lock))
            }
        };
        let scripted = u32_at(bytes, SCRIPT_NODES) != 0;
        // A block of the encounters or the spawn zones, from the payload
        // or (grown by an earlier save) the metadata past it.
        let mut nested = |at: u32, len: u32| -> Result<Vec<u8>> {
            let inside = at
                .checked_sub(address)
                .filter(|&s| u64::from(s) + u64::from(len) <= u64::from(size));
            match inside {
                Some(s) => Ok(bytes[s as usize..(s + len) as usize].to_vec()),
                None if at >= address && at < address + size => {
                    Err(Error::Invalid("a block runs past the scenario payload"))
                }
                None => fetch(at, len),
            }
        };
        let mut encounters = crate::encounters::EncounterState::decode(bytes, &mut nested);
        let spawn_zones = crate::spawn_zones::SpawnZones::decode(bytes, &mut nested);
        let flocks = flocks::FlockState::decode(bytes, &tags, &mut nested);
        let cameras = cameras::Cameras::decode(bytes, &mut nested);
        let recording_names = recordings::decode(bytes, &mut nested);
        encounters.scripted = scripted;
        // Blocks this editor writes must not overlap each other, or one
        // patch would change another block's element.
        let mut spans: Vec<(u64, u64)> = blocks
            .iter()
            .filter(|b| !b.is_empty())
            .map(|b| (b.address, b.len(), b.def.stride))
            .chain((!names.is_empty()).then_some((
                names.address,
                names.len(),
                layout::OBJECT_NAME_STRIDE,
            )))
            .map(|(address, n, stride)| {
                let a = u64::from(address);
                (a, a + n as u64 * u64::from(stride))
            })
            .collect();
        spans.sort();
        if spans.windows(2).any(|w| w[0].1 > w[1].0) {
            return Err(Error::Invalid("scenario placement blocks overlap"));
        }
        // The volume blocks are written the same way: one that overlaps
        // another block is drawn but not edited.
        for (kind, block) in VolumeKind::ALL.iter().zip(&volume_blocks) {
            if block.is_empty() {
                continue;
            }
            let a = u64::from(block.address);
            spans.push((a, a + block.len() as u64 * u64::from(kind.block().1)));
        }
        spans.sort();
        if volume_lock.is_none() && spans.windows(2).any(|w| w[0].1 > w[1].0) {
            volume_lock = Some("a volume block overlaps another block".into());
        }
        Ok(Self {
            tag,
            address,
            size,
            blocks,
            names,
            volumes,
            volume_blocks,
            volume_names: HashMap::new(),
            strings: None,
            volume_strings: Vec::new(),
            script_volumes: Vec::new(),
            script_objects: Vec::new(),
            script_groups: Vec::new(),
            volume_lock,
            scripted,
            tags,
            tag_patches: Vec::new(),
            bsp_patches: Vec::new(),
            tag_grown: Vec::new(),
            tag_trees: Vec::new(),
            tag_strings: Vec::new(),
            recording_patches: Vec::new(),
            recording_grown: Vec::new(),
            recording_doc: None,
            recording_names,
            script_patches: Vec::new(),
            script_grown: Vec::new(),
            script_doc: None,
            script_doc_short: false,
            cinematic_patches: Vec::new(),
            cameras,
            payload: bytes.into(),
            data: std::collections::BTreeMap::new(),
            geometry: GeometryChanges::default(),
            bitmap: GeometryChanges::default(),
            sound: GeometryChanges::default(),
            art_rev: 0,
            expected: std::collections::BTreeSet::new(),
            play_tags: None,
            index_slots: 0,
            areas: std::collections::BTreeMap::new(),
            areas_loaded: Vec::new(),
            areas_opened: std::collections::BTreeMap::new(),
            labels: std::collections::BTreeMap::new(),
            level_ids: std::collections::BTreeMap::new(),
            level_next: 1,
            plants: Default::default(),
            fog: Default::default(),
            flocks,
            encounters,
            spawn_zones,
        })
    }

    /// Every netgame flag's type, identifier and position, by index: what
    /// an areas record's rows find their flags by
    /// ([`game_markers::record::place`]).
    fn record_flags(&self) -> Vec<game_markers::record::Flag> {
        let flags = BlockKind::NetgameFlags;
        (0..self.block(flags).len())
            .map(|i| game_markers::record::Flag {
                flag_type: self
                    .get(flags, i, "type")
                    .ok()
                    .and_then(Value::as_int)
                    .and_then(|v| i16::try_from(v).ok())
                    .unwrap_or(-1),
                identifier: self
                    .get(flags, i, "identifier")
                    .ok()
                    .and_then(Value::as_int)
                    .and_then(|v| i16::try_from(v).ok())
                    .unwrap_or(-1),
                at: self
                    .get(flags, i, "position")
                    .ok()
                    .and_then(Value::as_vec3)
                    .unwrap_or([0.0; 3]),
            })
            .collect()
    }

    /// The rows of the areas record a save writes: one for each flag that
    /// has an area, in flag order.
    pub fn area_rows(&self) -> Vec<game_markers::record::Row> {
        let flags = self.record_flags();
        self.flag_areas()
            .into_iter()
            .map(|(i, area)| game_markers::record::Row {
                index: i as u32,
                flag_type: flags[i].flag_type,
                identifier: flags[i].identifier,
                at: flags[i].at,
                area: Some(area.clone()),
                // Studio has no show control yet: a Studio map's flags are
                // the base map's, which shows none.
                show: false,
            })
            .collect()
    }

    /// The areas record a save appends to the map
    /// (`game_markers::record`), or none when no flag has an area.
    pub fn area_record(&self) -> Option<Vec<u8>> {
        let rows = self.area_rows();
        (!rows.is_empty()).then(|| game_markers::record::encode(&rows))
    }

    /// Takes the areas a map was saved with: each row goes to the flag it
    /// finds ([`game_markers::record::place`]) and is not an edit. Returns
    /// how many rows found no flag (the flag was moved or changed type
    /// since); those are dropped.
    pub fn load_areas(&mut self, rows: &[game_markers::record::Row]) -> usize {
        let (placed, lost) = game_markers::record::place(rows, &self.record_flags());
        for (index, area) in placed {
            // Stored as read: `Area::validate` passed in the decoder.
            let _ = self.write_area(index, Some(area));
        }
        self.areas_loaded = self.area_record().unwrap_or_default();
        self.areas_opened = self.areas.clone();
        lost.len()
    }

    /// The area of netgame flag `index`, if it has one.
    pub fn area(&self, index: usize) -> Option<&game_markers::Area> {
        let id = self.block(BlockKind::NetgameFlags).placement_id(index)?;
        self.areas.get(&id)
    }

    /// Every netgame flag's stored area, by flag index.
    pub fn flag_areas(&self) -> Vec<(usize, &game_markers::Area)> {
        (0..self.block(BlockKind::NetgameFlags).len())
            .filter_map(|i| Some((i, self.area(i)?)))
            .collect()
    }

    /// The rules host numbers built-in hills by flag type (11 through 18).
    /// A retail ring can include flags with several raw identifiers.
    pub fn hill_members(&self, index: usize) -> impl Iterator<Item = usize> + '_ {
        let flags = BlockKind::NetgameFlags;
        let ty = move |i| self.get(flags, i, "type").ok()?.as_int();
        let mine = ty(index).filter(|n| (11..=18).contains(n));
        (0..self.block(flags).len()).filter(move |&i| mine.is_some() && ty(i) == mine)
    }

    /// Three or more flags of a hill type make one ring.
    pub fn is_hill_corner(&self, index: usize) -> bool {
        self.hill_members(index).nth(2).is_some()
    }

    /// The netgame flags that share flag `index`'s identifier and type
    /// family, in block order, `index` among them: a
    /// territory's flags, or a teleporter channel's senders and receivers
    /// (types 7 and 8 are one family). Empty for no such flag.
    pub fn flag_group(&self, index: usize) -> Vec<usize> {
        let flags = BlockKind::NetgameFlags;
        let key = |i: usize| {
            let ty = self.get(flags, i, "type").ok()?.as_int()?;
            let id = self.get(flags, i, "identifier").ok()?.as_int()?;
            Some((flag_family(ty), id))
        };
        let Some(mine) = key(index) else {
            return Vec::new();
        };
        (0..self.block(flags).len()).filter(|&i| key(i) == Some(mine)).collect()
    }

    /// The smallest identifier, from 0, that no netgame flag of `ty`'s
    /// family uses: a new channel, territory or hill group.
    pub fn next_free_identifier(&self, ty: i64) -> i64 {
        let flags = BlockKind::NetgameFlags;
        let family = flag_family(ty);
        let used: std::collections::BTreeSet<i64> = (0..self.block(flags).len())
            .filter(|&i| {
                self.get(flags, i, "type").ok().and_then(Value::as_int).map(flag_family)
                    == Some(family)
            })
            .filter_map(|i| self.get(flags, i, "identifier").ok().and_then(Value::as_int))
            .collect();
        (0..).find(|n| !used.contains(n)).unwrap_or(0)
    }

    /// Sets or clears (`None`) netgame flag `index`'s area, and returns
    /// the one it replaced. Refused, with `Area::validate`'s sentence, for
    /// an area the tools may not store, and for one on a hill's corner.
    pub fn set_area(
        &mut self,
        index: usize,
        area: Option<game_markers::Area>,
    ) -> Result<Option<game_markers::Area>> {
        if let Some(a) = &area {
            a.validate().map_err(|e| Error::Declined(e.to_string()))?;
            if self.is_hill_corner(index) {
                return Err(Error::Declined("a hill with corners takes no area".into()));
            }
        }
        self.write_area(index, area)
    }

    /// [`Self::set_area`] without the checks, for an undo.
    pub(crate) fn write_area(
        &mut self,
        index: usize,
        area: Option<game_markers::Area>,
    ) -> Result<Option<game_markers::Area>> {
        let flags = BlockKind::NetgameFlags;
        let id = self
            .block(flags)
            .placement_id(index)
            .ok_or(Error::NoEntry(flags, index))?;
        Ok(match area {
            Some(a) => self.areas.insert(id, a),
            None => self.areas.remove(&id),
        })
    }

    pub fn block(&self, kind: BlockKind) -> &Block {
        self.blocks
            .iter()
            .find(|b| b.def.kind == kind)
            .expect("every kind is read")
    }
    fn block_mut(&mut self, kind: BlockKind) -> &mut Block {
        self.blocks
            .iter_mut()
            .find(|b| b.def.kind == kind)
            .expect("every kind is read")
    }

    fn locate(
        &self,
        kind: BlockKind,
        index: usize,
        field: &str,
    ) -> Result<(&[u8], &'static FieldDef)> {
        let block = self.block(kind);
        let def = block
            .def
            .field(field)
            .ok_or(Error::NoField(field.to_owned()))?;
        let entry = block.entry(index).ok_or(Error::NoEntry(kind, index))?;
        Ok((entry, def))
    }

    /// A field's current value.
    pub fn get(&self, kind: BlockKind, index: usize, field: &str) -> Result<Value> {
        let (entry, def) = self.locate(kind, index, field)?;
        Ok(read_field(entry, def))
    }

    /// The value the source map gave `field` of this placement: what
    /// Reset puts back. `None` for a placement added since the map was
    /// opened, or a field the block does not have.
    pub fn shipped(&self, kind: BlockKind, index: usize, field: &str) -> Option<Value> {
        let block = self.block(kind);
        let def = block.def.field(field)?;
        let PlacementId::Source(at) = block.placement_id(index)? else {
            return None;
        };
        block.source_entries().get(at).map(|entry| read_field(entry, def))
    }

    /// Set a field after validating the value. Returns the previous value.
    /// Read-only fields, wrong types, out-of-range integers, nonfinite
    /// floats, palette indices outside the palette and references to tags
    /// that are absent or of a group the field does not accept are refused.
    pub fn set(
        &mut self,
        kind: BlockKind,
        index: usize,
        field: &str,
        value: Value,
    ) -> Result<Value> {
        let (_, def) = self.locate(kind, index, field)?;
        if !def.editable {
            return Err(Error::ReadOnly(def.name));
        }
        self.validate(kind, def, value)?;
        self.write(kind, index, field, value)
    }

    /// Write a field without validation: undo uses it to restore source
    /// values exactly, even ones the validator would refuse as new input.
    pub(crate) fn write(
        &mut self,
        kind: BlockKind,
        index: usize,
        field: &str,
        value: Value,
    ) -> Result<Value> {
        let (entry, def) = self.locate(kind, index, field)?;
        let old = read_field(entry, def);
        let bytes = encode_field(def, value)?;
        let at = def.offset as usize;
        self.block_mut(kind).entries[index][at..at + bytes.len()].copy_from_slice(&bytes);
        Ok(old)
    }

    fn validate(&self, kind: BlockKind, def: &FieldDef, value: Value) -> Result<()> {
        match (def.ty, value) {
            (FieldType::Vec3, Value::Vec3(v)) if v.iter().all(|x| x.is_finite()) => {}
            (FieldType::F32, Value::Float(v)) if v.is_finite() => {
                if def.role == Role::Scale && v < 0.0 {
                    return Err(Error::Value(def.name, "scale must not be negative"));
                }
            }
            (FieldType::Vec3 | FieldType::F32, Value::Vec3(_) | Value::Float(_)) => {
                return Err(Error::Value(def.name, "must be finite"));
            }
            (FieldType::U8 | FieldType::I16 | FieldType::U16 | FieldType::U32, Value::Int(v)) => {
                let (lo, hi) = match def.ty {
                    FieldType::U8 => (0, 0xff),
                    FieldType::I16 => (-0x8000, 0x7fff),
                    FieldType::U16 => (0, 0xffff),
                    _ => (0, 0xffff_ffff),
                };
                if !(lo..=hi).contains(&v) {
                    return Err(Error::Value(def.name, "out of range for its type"));
                }
                if def.role == Role::PaletteIndex {
                    let n = self.block(kind).palette.len() as i64;
                    if v != -1 && !(0..n).contains(&v) {
                        return Err(Error::Value(def.name, "not an entry of the palette"));
                    }
                }
                if devices::is_group_field(def) {
                    let n = self.block(BlockKind::DeviceGroups).len() as i64;
                    if v != -1 && !(0..n).contains(&v) {
                        return Err(Error::Value(def.name, "not a device group of this level"));
                    }
                }
            }
            (FieldType::TagRef, Value::Tag(r)) => {
                if !r.is_none() {
                    let info = self
                        .tags
                        .get(&r.id)
                        .ok_or(Error::Value(def.name, "tag is not in this map"))?;
                    if info.group != r.group {
                        return Err(Error::Value(def.name, "group does not match the tag"));
                    }
                    if !layout::ITEM_GROUPS.contains(&r.group.0) {
                        return Err(Error::Value(def.name, "group is not accepted here"));
                    }
                }
            }
            _ => return Err(Error::Value(def.name, "wrong value type")),
        }
        Ok(())
    }

    /// Whether any element differs from the source.
    pub fn is_modified(&self) -> bool {
        self.level_modified() || self.data_modified() || self.encounters.is_modified()
    }

    /// The kinds of edit the map holds that no edit line says, by name. A
    /// local package holds the tag editor's changes as edit lines and the
    /// Modeling tool's geometry as a map patch. It holds "placements",
    /// "areas", "AI marks" (the flags' labels, [`ground`], which the whole
    /// map does not write) and "encounters" as a level document ([`level`]),
    /// and "plants", "fog" and "creatures" as documents of their own
    /// ([`plants`], [`fog`], [`flocks`]), which the whole map does not
    /// write. "scripts" are in the level document as far as
    /// [`Self::scripts_said`], "recordings" when [`Self::recordings_said`],
    /// and "cinematics" when [`Self::cameras_doc`] is no error. The rest
    /// (the resized data, and the bitmaps and sounds written into the map)
    /// saves only with the whole map: Export map, or a map package.
    pub fn edits_beyond_lines(&self) -> Vec<&'static str> {
        let writes = |g: &GeometryChanges| {
            !(g.patches.is_empty()
                && g.bsp_patches.is_empty()
                && g.raw_patches.is_empty()
                && g.raw_appends.is_empty()
                && g.grown.is_empty()
                && g.moved.is_empty())
        };
        let mut out = Vec::new();
        if self.level_modified() {
            out.push("placements");
        }
        if !self.plants.is_empty() {
            out.push("plants");
        }
        if !self.fog.is_empty() {
            out.push("fog");
        }
        if self.flocks() != self.source_flocks() {
            out.push("creatures");
        }
        if self.encounters.is_modified() {
            out.push("encounters");
        }
        if self.data_modified() {
            out.push("resized data");
        }
        if self.areas_modified() {
            out.push("areas");
        }
        if !self.flag_labels().is_empty() {
            out.push("AI marks");
        }
        if !self.recording_patches.is_empty() || !self.recording_grown.is_empty() {
            out.push("recordings");
        }
        if !self.script_patches.is_empty() || !self.script_grown.is_empty() {
            out.push("scripts");
        }
        if !self.cinematic_patches.is_empty() {
            out.push("cinematics");
        }
        if writes(&self.bitmap) {
            out.push("bitmaps");
        }
        if writes(&self.sound) {
            out.push("sounds");
        }
        out
    }

    /// What a save must write: the minimal fixed-size patches for blocks
    /// that fit their source space (one per contiguous run of changed
    /// bytes, plus the root count when it changed), and a full copy of each
    /// block that outgrew it. Unchanged bytes are never written; a removal
    /// leaves the old tail element's bytes in place as dead data.
    pub fn changes(&self) -> Changes {
        self.changes_with(&self.geometry, &self.bitmap)
    }

    /// [`Self::changes`] without the tag editor's and the Modeling tool's:
    /// what is placed on the level, and what the other tools changed.
    pub fn placed_changes(&self) -> Changes {
        self.changes_over(Changes::default(), &GeometryChanges::default(), &self.bitmap)
    }

    /// [`Self::changes`] with these writes in place of the Modeling and
    /// Textures tools' last ones.
    pub(crate) fn changes_with(&self, geometry: &GeometryChanges, bitmap: &GeometryChanges) -> Changes {
        let tags = Changes {
            patches: self.tag_patches.clone(),
            bsp_patches: self.bsp_patches.clone(),
            tag_grown: self.tag_grown.clone(),
            tree_grown: self.tag_trees.clone(),
            strings: self.tag_strings.clone(),
            ..Changes::default()
        };
        self.changes_over(tags, geometry, bitmap)
    }

    /// The other tools' writes, after the tag editor's in `tags`.
    fn changes_over(&self, tags: Changes, geometry: &GeometryChanges, bitmap: &GeometryChanges) -> Changes {
        let mut out = Changes {
            raw_patches: geometry.raw_patches.clone(),
            raw_appends: geometry.raw_appends.clone(),
            geometry_grown: geometry.grown.clone(),
            geometry_refusal: geometry.refusal.clone(),
            from_disc: geometry.from_disc || bitmap.from_disc,
            ..tags
        };
        // The areas count as a change when they are not the ones the map
        // was opened with; a map opened with areas and left alone has none.
        let record = self.area_record().unwrap_or_default();
        if record != self.areas_loaded {
            out.areas = Some(record);
        }
        out.patches.extend(self.recording_patches.iter().cloned());
        out.tag_grown.extend(self.recording_grown.iter().cloned());
        out.patches.extend(self.script_patches.iter().cloned());
        out.tag_grown.extend(self.script_grown.iter().cloned());
        out.patches.extend(self.cinematic_patches.iter().cloned());
        out.patches.extend(geometry.patches.iter().cloned());
        out.bsp_patches
            .extend(geometry.bsp_patches.iter().cloned());
        // The Textures tool's writes go out the same way, after the
        // Modeling tool's (a raw block patch never shares a block with a
        // grown one: bitmap pixels and mesh sections are other blocks).
        out.patches.extend(bitmap.patches.iter().cloned());
        out.raw_patches.extend(bitmap.raw_patches.iter().cloned());
        out.raw_appends.extend(bitmap.raw_appends.iter().cloned());
        out.geometry_grown.extend(bitmap.grown.iter().cloned());
        out.tag_moves.extend(geometry.moved.iter().cloned());
        out.tag_moves.extend(bitmap.moved.iter().cloned());
        out.bitmap_refusal = bitmap.refusal.clone();
        // The Sound window's mouth curves: raw patches in the extra-info
        // resource, a block no other tool patches.
        out.raw_patches.extend(self.sound.raw_patches.iter().cloned());
        out.sound_refusal = self.sound.refusal.clone();
        out.level_refusal = self.expected_refusal();
        for b in &self.blocks {
            let root = self.address + b.def.offset;
            out.tag_grown.extend(b.palette_grown(self.address));
            if b.len() > b.capacity() {
                out.grown.push(Grown {
                    kind: b.def.kind,
                    root,
                    count: b.len() as u32,
                    bytes: b.entries.concat(),
                });
                continue;
            }
            diff_into(
                &mut out.patches,
                b.address,
                b.def.stride,
                &b.entries,
                &b.original,
            );
            if b.len() != b.capacity() {
                out.patches
                    .push((root, (b.len() as u32).to_le_bytes().to_vec()));
            }
        }
        self.names
            .changes(self.address, &mut out.patches, &mut out.tag_grown);
        // The volume blocks, by the same rules; one that outgrew its
        // source is written as the tag editor's grown blocks are.
        let triggers = self.volume_rows(&mut out.strings);
        for (kind, b) in VolumeKind::ALL.iter().zip(&self.volume_blocks) {
            let (offset, stride) = kind.block();
            let root = self.address + offset;
            let rows = match kind {
                VolumeKind::Trigger => &*triggers,
                VolumeKind::Kill | VolumeKind::BspSwitch => b.entries(),
            };
            if b.len() > b.capacity() {
                out.tag_grown.push(TagGrown {
                    root,
                    count: b.len() as u32,
                    bytes: rows.concat(),
                });
                continue;
            }
            diff_into(&mut out.patches, b.address, stride, rows, &b.original);
            if b.len() != b.capacity() {
                out.patches
                    .push((root, (b.len() as u32).to_le_bytes().to_vec()));
            }
        }
        self.data_changes(&mut out.patches, &mut out.tag_grown);
        self.encounters.changes(
            self.address,
            &mut out.patches,
            &mut out.tag_grown,
            &mut out.tree_grown,
        );
        out.patches.sort();
        out
    }

    /// The spawn zones ([`crate::spawn_zones`]).
    pub fn spawn_zones(&self) -> &crate::spawn_zones::SpawnZones {
        &self.spawn_zones
    }

    /// The campaign encounter blocks ([`crate::encounters`]).
    pub fn encounters(&self) -> &crate::encounters::EncounterState {
        &self.encounters
    }

    /// Make the encounters `next`. Returns what they were, for an undo.
    /// Refused while the blocks do not read.
    pub(crate) fn set_encounters(
        &mut self,
        next: crate::encounters::Encounters,
    ) -> Result<crate::encounters::Encounters> {
        if let Some(why) = &self.encounters.error {
            return Err(Error::Declined(format!("the encounters do not read: {why}")));
        }
        Ok(std::mem::replace(&mut self.encounters.now, next))
    }

    /// Replace the patches to other tags' bytes (every changed run, not a
    /// delta). Refused when one touches this scenario's payload, which
    /// the placement blocks own.
    pub fn set_tag_patches(&mut self, patches: Vec<(u32, Vec<u8>)>) -> Result<()> {
        let (lo, hi) = (
            u64::from(self.address),
            u64::from(self.address) + u64::from(self.size),
        );
        if patches.iter().any(|(a, b)| {
            let (a, e) = (u64::from(*a), u64::from(*a) + b.len() as u64);
            a < hi && lo < e
        }) {
            return Err(Error::Refused(
                "the level's own bytes are changed in World",
            ));
        }
        replace(&mut self.tag_patches, patches, &mut self.art_rev);
        Ok(())
    }

    /// Moves on when the writes a renderer reads change: the tag editor's,
    /// the Modeling tool's or the Textures tool's. Setting the same ones
    /// again leaves it. Placements have `Session::placement_rev`.
    pub fn art_rev(&self) -> u64 {
        self.art_rev
    }

    /// The patches to other tags' bytes.
    pub fn tag_patches(&self) -> &[(u32, Vec<u8>)] {
        &self.tag_patches
    }

    /// Replace the BSP region patches. Save checks the ranges against the source map.
    pub fn set_bsp_patches(&mut self, patches: Vec<BspPatch>) {
        replace(&mut self.bsp_patches, patches, &mut self.art_rev);
    }

    /// Replace the Modeling tool's writes (all of them, not a delta).
    /// Refused when a tag patch touches this scenario's payload. A patch
    /// that overlaps the tag editor's is refused by the save, which names
    /// both as overlapping edits.
    pub fn set_geometry_changes(&mut self, changes: GeometryChanges) -> Result<()> {
        let (lo, hi) = (
            u64::from(self.address),
            u64::from(self.address) + u64::from(self.size),
        );
        if changes.patches.iter().any(|(a, b)| {
            let (a, e) = (u64::from(*a), u64::from(*a) + b.len() as u64);
            a < hi && lo < e
        }) {
            return Err(Error::Refused(
                "the level's own bytes are changed in World",
            ));
        }
        for g in &changes.grown {
            let (a, e) = (u64::from(g.pair), u64::from(g.pair) + 8);
            if g.pair_space.is_none() && a < hi && lo < e {
                return Err(Error::Refused(
                    "the level's own bytes are changed in World",
                ));
            }
            if g.bytes.is_empty() || g.count == 0 {
                return Err(Error::Refused("a list of a tag would be saved with no elements in it"));
            }
        }
        replace(&mut self.geometry, changes, &mut self.art_rev);
        Ok(())
    }
    /// The Modeling tool's writes.
    pub fn geometry_changes(&self) -> &GeometryChanges {
        &self.geometry
    }

    /// Replace the Textures tool's writes (all of them, not a delta):
    /// metadata patches for the images' records, raw block patches for
    /// pixels in this map, new raw blocks for pixels that grew or came from
    /// a shared cache (`assets::write`). Refused, like
    /// [`Self::set_geometry_changes`], when a patch touches this scenario's
    /// payload. The `refusal` makes the save fail before it writes.
    pub fn set_bitmap_changes(&mut self, changes: GeometryChanges) -> Result<()> {
        let (lo, hi) = (
            u64::from(self.address),
            u64::from(self.address) + u64::from(self.size),
        );
        if changes.patches.iter().any(|(a, b)| {
            let (a, e) = (u64::from(*a), u64::from(*a) + b.len() as u64);
            a < hi && lo < e
        }) {
            return Err(Error::Refused(
                "the level's own bytes are changed in World",
            ));
        }
        if changes.moved.iter().any(|m| m.tag == self.tag) {
            return Err(Error::Refused(
                "the level's own bytes are changed in World",
            ));
        }
        replace(&mut self.bitmap, changes, &mut self.art_rev);
        Ok(())
    }
    /// The Textures tool's writes.
    pub fn bitmap_changes(&self) -> &GeometryChanges {
        &self.bitmap
    }

    /// Replace the Sound window's writes (all of them, not a delta): raw
    /// block patches inside a sound's extra-info resource
    /// (docs/apps/studio/rich-editors.md, "Sounds and facial animation"). Only
    /// `raw_patches` and `refusal` are taken; any other write is refused,
    /// because a mouth curve edit never changes a length or a tag. The
    /// `refusal` makes the save fail before it writes.
    pub fn set_sound_changes(&mut self, changes: GeometryChanges) -> Result<()> {
        if !(changes.patches.is_empty()
            && changes.bsp_patches.is_empty()
            && changes.raw_appends.is_empty()
            && changes.grown.is_empty()
            && changes.moved.is_empty())
        {
            return Err(Error::Refused(
                "a mouth curve edit writes raw bytes in place and nothing else",
            ));
        }
        self.sound = changes;
        Ok(())
    }
    /// The Sound window's writes.
    pub fn sound_changes(&self) -> &GeometryChanges {
        &self.sound
    }

    /// Replace the recordings block's writes (all of them, not a delta):
    /// patches to the scenario's own `recorded_animation` elements, their
    /// count and the streams written in place, and the streams that
    /// outgrew their source, appended at save with the element's
    /// `(size, address)` pair pointed at the copy
    /// (`hs::recording_edit::changes`). They are the scenario's bytes but
    /// no placement block's, so they go out beside the blocks' own.
    /// Refused when a grown stream's pair lies outside the scenario's
    /// payload or a patch covers it.
    pub fn set_recording_changes(
        &mut self,
        patches: Vec<(u32, Vec<u8>)>,
        grown: Vec<TagGrown>,
    ) -> Result<()> {
        let (lo, hi) = (self.address, self.address.saturating_add(self.size));
        for g in &grown {
            let end = g.root.saturating_add(8);
            if g.root < lo || end > hi {
                return Err(Error::Refused(
                    "a grown recording's pair is outside the scenario's payload",
                ));
            }
            if patches
                .iter()
                .any(|(a, b)| *a < end && g.root < a.saturating_add(b.len() as u32))
            {
                return Err(Error::Refused("a grown recording's pair is also patched"));
            }
            if g.bytes.is_empty() || g.count == 0 {
                return Err(Error::Refused("a grown recording has no bytes"));
            }
        }
        self.recording_patches = patches;
        self.recording_grown = grown;
        Ok(())
    }
    /// Say what the recordings block's writes are in a level document, or
    /// none for the map's own. Whoever makes them says it, as with
    /// [`Self::keep_scripts`].
    pub fn keep_recordings(&mut self, doc: Option<content::level_doc::RecordingsDoc>) {
        self.recording_doc = doc;
    }
    /// The changed recordings as a level document says them.
    pub fn recordings_doc(&self) -> Option<&content::level_doc::RecordingsDoc> {
        self.recording_doc.as_ref()
    }
    /// Whether [`Self::recordings_doc`] says the block's writes.
    pub fn recordings_said(&self) -> bool {
        let written = !self.recording_patches.is_empty() || !self.recording_grown.is_empty();
        written == self.recording_doc.is_some()
    }
    /// The recordings block's in-place writes and grown streams.
    pub fn recording_changes(&self) -> (&[(u32, Vec<u8>)], &[TagGrown]) {
        (&self.recording_patches, &self.recording_grown)
    }

    /// Replace the script tables' writes (all of them, not a delta): the
    /// patches to the nodes, string data, scripts, globals and references
    /// the scenario's header describes, written in place, and the tables
    /// that outgrew their source, appended at save with the header's
    /// `(count, address)` pair pointed at the copy (`hs::table_writes`).
    /// They are the scenario's bytes but no placement block's, so they go
    /// out beside the blocks' own. Refused when a grown table's pair lies
    /// outside the scenario's payload or a patch covers it.
    pub fn set_script_changes(
        &mut self,
        patches: Vec<(u32, Vec<u8>)>,
        grown: Vec<TagGrown>,
    ) -> Result<()> {
        let (lo, hi) = (self.address, self.address.saturating_add(self.size));
        for g in &grown {
            let end = g.root.saturating_add(8);
            if g.root < lo || end > hi {
                return Err(Error::Refused(
                    "a grown script table's pair is outside the scenario's payload",
                ));
            }
            if patches
                .iter()
                .any(|(a, b)| *a < end && g.root < a.saturating_add(b.len() as u32))
            {
                return Err(Error::Refused("a grown script table's pair is also patched"));
            }
            if g.bytes.is_empty() || g.count == 0 {
                return Err(Error::Refused("a grown script table has no bytes"));
            }
        }
        self.script_patches = patches;
        self.script_grown = grown;
        Ok(())
    }
    /// The script tables' in-place writes and grown tables.
    pub fn script_changes(&self) -> (&[(u32, Vec<u8>)], &[TagGrown]) {
        (&self.script_patches, &self.script_grown)
    }

    /// Say what the script tables' writes are in a level document: the
    /// sources of the definitions they change, or none for the map's own
    /// scripts. Whoever compiles them says it, for a scenario holds tables
    /// and no source.
    pub fn keep_scripts(&mut self, doc: Option<content::level_doc::ScriptsDoc>) {
        self.script_doc = doc;
        self.script_doc_short = false;
    }
    /// Say that no document says the writes as they are. The one there was
    /// stays, for it is what the package has.
    pub fn scripts_unsaid(&mut self) {
        self.script_doc_short = true;
    }
    /// The changed scripts as a level document says them.
    pub fn scripts_doc(&self) -> Option<&content::level_doc::ScriptsDoc> {
        self.script_doc.as_ref()
    }
    /// Whether [`Self::scripts_doc`] says all the script tables' writes.
    pub fn scripts_said(&self) -> bool {
        let written = !self.script_patches.is_empty() || !self.script_grown.is_empty();
        !self.script_doc_short && written == self.script_doc.is_some()
    }

    /// Replace the cutscene blocks' writes (all of them, not a delta):
    /// patches to the scenario's own camera point, cutscene flag and
    /// title elements, written in place (`hs::cinematic::level`; the
    /// editor's Cinematics panel diffs its edited elements against the
    /// source's). They are the scenario's bytes but no placement block's,
    /// so they go out beside the blocks' own. An empty patch is refused.
    pub fn set_cinematic_changes(&mut self, patches: Vec<(u32, Vec<u8>)>) -> Result<()> {
        if patches.iter().any(|(_, b)| b.is_empty()) {
            return Err(Error::Refused("a cutscene patch has no bytes"));
        }
        self.cinematic_patches = patches;
        Ok(())
    }
    /// The cutscene blocks' in-place writes.
    pub fn cinematic_changes(&self) -> &[(u32, Vec<u8>)] {
        &self.cinematic_patches
    }

    /// Replace the other tags' grown blocks (all of them, not a delta):
    /// `trees` are the ones that hold grown blocks of their own.
    /// Refused when a block's pair lies in this scenario's payload, or a
    /// patch from [`Self::set_tag_patches`] covers it (the pair is written
    /// at save, once the copy has its address), and when one of
    /// [`Self::tag_trees`] writes it.
    pub fn set_tag_grown(&mut self, grown: Vec<TagGrown>) -> Result<()> {
        self.check_tag_blocks(&grown, &self.tag_trees)?;
        replace(&mut self.tag_grown, grown, &mut self.art_rev);
        Ok(())
    }
    /// Whether another tag's block may be written whole: what
    /// [`Self::set_tag_grown`] and [`Self::set_tag_trees`] both refuse.
    fn check_tag_grown(&self, root: u32, count: u32, bytes: &[u8]) -> Result<()> {
        let (lo, hi) = (self.address, self.address.saturating_add(self.size));
        let end = root.saturating_add(8);
        if root < hi && lo < end {
            return Err(Error::Refused(
                "the level's own bytes are changed in World",
            ));
        }
        if self
            .tag_patches
            .iter()
            .any(|(a, b)| *a < end && root < a.saturating_add(b.len() as u32))
        {
            return Err(Error::Refused("a grown block's pair is also patched"));
        }
        if bytes.is_empty() || count == 0 {
            return Err(Error::Refused("a list of a tag would be saved with no elements in it"));
        }
        Ok(())
    }
    /// The other tags' grown blocks.
    pub fn tag_grown(&self) -> &[TagGrown] {
        &self.tag_grown
    }
    /// Replace the other tags' grown blocks that hold blocks of their own
    /// (all of them, not a delta). Refused for what [`Self::set_tag_grown`]
    /// refuses, for a pair that [`Self::tag_grown`] already writes, and for
    /// a `rebase` offset whose word is not within `bytes`.
    pub fn set_tag_trees(&mut self, trees: Vec<TreeGrown>) -> Result<()> {
        self.check_tag_blocks(&self.tag_grown, &trees)?;
        replace(&mut self.tag_trees, trees, &mut self.art_rev);
        Ok(())
    }
    /// Replace both sets at once, by the rules of [`Self::set_tag_grown`]
    /// and [`Self::set_tag_trees`]: a block that moves from one to the other
    /// is in exactly one before and after. A refusal changes neither.
    pub fn set_tag_blocks(&mut self, grown: Vec<TagGrown>, trees: Vec<TreeGrown>) -> Result<()> {
        self.check_tag_blocks(&grown, &trees)?;
        replace(&mut self.tag_grown, grown, &mut self.art_rev);
        replace(&mut self.tag_trees, trees, &mut self.art_rev);
        Ok(())
    }
    /// Whether the two sets may be written together.
    fn check_tag_blocks(&self, grown: &[TagGrown], trees: &[TreeGrown]) -> Result<()> {
        for g in grown {
            self.check_tag_grown(g.root, g.count, &g.bytes)?;
        }
        for t in trees {
            self.check_tag_grown(t.root, t.count, &t.bytes)?;
            let end = t.root.saturating_add(8);
            if grown
                .iter()
                .any(|g| g.root < end && t.root < g.root.saturating_add(8))
            {
                return Err(Error::Refused("a grown block's pair is written twice"));
            }
            let past = |at: u32| at.checked_add(4).is_none_or(|end| end as usize > t.bytes.len());
            if t.rebase.iter().any(|&at| past(at)) {
                return Err(Error::Refused(
                    "a grown block's nested pointer is past its bytes",
                ));
            }
        }
        Ok(())
    }
    /// The other tags' grown blocks that hold blocks.
    pub fn tag_trees(&self) -> &[TreeGrown] {
        &self.tag_trees
    }

    /// Replace the string IDs to add (all of them, in order: the first
    /// gets the index after the map's last). Their values are already in
    /// the patches that use them; the save checks each gets the index it
    /// was given.
    pub fn set_tag_strings(&mut self, strings: Vec<String>) {
        replace(&mut self.tag_strings, strings, &mut self.art_rev);
    }
    pub fn tag_strings(&self) -> &[String] {
        &self.tag_strings
    }

    /// A volume block's bytes.
    pub fn volume_block(&self, kind: VolumeKind) -> &VolumeBlock {
        &self.volume_blocks[kind.slot()]
    }

    /// Whether the map has compiled script nodes, which can name trigger
    /// volumes by index.
    pub fn is_scripted(&self) -> bool {
        self.scripted
    }

    /// Why entries of a volume block may not be changed or added, if they
    /// may not. BSP switches are read only: what else names a switch is
    /// not surveyed.
    pub fn volume_refusal(&self, kind: VolumeKind) -> Option<String> {
        if let Some(why) = &self.volume_lock {
            return Some(why.clone());
        }
        (kind == VolumeKind::BspSwitch).then(|| "BSP switches are read only".to_owned())
    }

    /// Whether the map's scripts name trigger volume `index` by its place, or
    /// may: it stays there.
    pub fn volume_named(&self, index: usize) -> bool {
        self.script_holds_volume(index) || (self.scripted && index < self.volume_block(VolumeKind::Trigger).capacity())
    }

    /// Why entry `index` of a volume block may not be removed, if it may
    /// not: a trigger volume a kill trigger or BSP switch names (each is
    /// named), one a script compiled here names by index or whose removal
    /// would move one, or a source volume of a scripted map, whose scripts
    /// may name it or the last volume by index.
    pub fn volume_remove_refusal(&self, kind: VolumeKind, index: usize) -> Option<String> {
        if let Some(why) = self.volume_refusal(kind) {
            return Some(why);
        }
        let block = self.volume_block(kind);
        if index >= block.len() {
            return Some(format!(
                "no {} {index} (the map has {})",
                kind.noun(),
                block.len()
            ));
        }
        if kind != VolumeKind::Trigger {
            return None;
        }
        let holders = self.volumes.holders(index);
        if !holders.is_empty() {
            let names: Vec<String> = holders.iter().map(|h| h.describe()).collect();
            return Some(format!(
                "{} is named by {}",
                self.volumes.label(index),
                names.join(" and ")
            ));
        }
        if let Some(flock) = self.flocks.holders(index).first() {
            return Some(format!("{} is the area of the flock {flock}", self.volumes.label(index)));
        }
        if let Some(why) = self.script_volume_refusal(index) {
            return Some(why);
        }
        (self.scripted && index < block.capacity()).then(|| {
            format!(
                "{} came with the map, whose scripts can name trigger volumes by index; \
                 only a volume added in this editor can be removed",
                self.volumes.label(index)
            )
        })
    }

    fn check_volume_entry(&self, kind: VolumeKind, entry: &[u8], count: usize) -> Result<()> {
        if entry.len() != kind.block().1 as usize {
            return Err(Error::Invalid("entry is not one element long"));
        }
        match kind {
            VolumeKind::Trigger if volumes::entry_frame(entry).axes().is_none() => {
                Err(Error::Value(
                    "frame",
                    "needs a finite origin, a positive size and two directions that are not parallel",
                ))
            }
            VolumeKind::Kill | VolumeKind::BspSwitch => {
                let v = volumes::named_volume(entry);
                if usize::try_from(v).ok().is_some_and(|v| v < count) {
                    Ok(())
                } else {
                    Err(Error::Value("trigger_volume", "names no trigger volume"))
                }
            }
            VolumeKind::Trigger => Ok(()),
        }
    }

    fn refresh_volumes(&mut self) {
        let [t, k, w] = &self.volume_blocks;
        let mut volumes = Volumes::from_rows(&t.entries, &k.entries, &w.entries);
        volumes.name_with(|id| self.volume_names.get(&id).cloned());
        self.volumes = volumes;
    }

    /// Replace entry `index` of a volume block after validating it.
    /// Returns the old bytes.
    pub fn set_volume(
        &mut self,
        kind: VolumeKind,
        index: usize,
        entry: Vec<u8>,
    ) -> Result<Vec<u8>> {
        if let Some(why) = self.volume_refusal(kind) {
            return Err(Error::Declined(why));
        }
        let triggers = self.volume_block(VolumeKind::Trigger).len();
        self.check_volume_entry(kind, &entry, triggers)?;
        self.write_volume(kind, index, entry)
    }

    /// Replace a volume entry without validation (undo).
    pub(crate) fn write_volume(
        &mut self,
        kind: VolumeKind,
        index: usize,
        entry: Vec<u8>,
    ) -> Result<Vec<u8>> {
        let block = &mut self.volume_blocks[kind.slot()];
        let slot = block
            .entries
            .get_mut(index)
            .ok_or_else(|| Error::Declined(format!("no {} {index}", kind.noun())))?;
        if slot.len() != entry.len() {
            return Err(Error::Invalid("entry is not one element long"));
        }
        let old = std::mem::replace(slot, entry);
        self.refresh_volumes();
        Ok(old)
    }

    /// Set trigger volume `index`'s frame (squared, every other byte
    /// kept). Returns the old entry.
    pub fn set_volume_frame(&mut self, index: usize, frame: &Frame) -> Result<Vec<u8>> {
        let like = self
            .volume_block(VolumeKind::Trigger)
            .entry(index)
            .ok_or_else(|| Error::Declined(format!("no trigger volume {index}")))?;
        let frame = frame.squared().unwrap_or(*frame);
        let entry = volumes::trigger_entry(Some(like), &frame);
        self.set_volume(VolumeKind::Trigger, index, entry)
    }

    /// Structure BSPs in scenario order, the indices the switch table uses.
    pub fn structure_bsps(&self) -> Result<Vec<TagId>> {
        tags::structure::scenario_bsp_ids(&tags::geometry::TagView::new(&self.payload, self.address))
            .map_err(|why| Error::Declined(why.to_string()))
    }

    /// Validate a new switch. Existing switch records retain their indices.
    pub fn check_bsp_link(&self, link: volumes::BspSwitch) -> Result<()> {
        if let Some(why) = &self.volume_lock {
            return Err(Error::Declined(why.clone()));
        }
        let count = self.structure_bsps()?.len();
        let endpoints = [link.from, link.to];
        if link.from == link.to || endpoints.iter().any(|&bsp| {
            usize::try_from(bsp).map_or(true, |index| index >= count)
        }) {
            return Err(Error::Value("BSP", "choose two different BSPs from this scenario"));
        }
        let volume = usize::try_from(link.volume).ok().and_then(|i| self.volumes.triggers.get(i));
        if !volume.is_some_and(volumes::TriggerVolume::in_world) {
            return Err(Error::Value("trigger_volume", "choose a world-space trigger volume"));
        }
        if self.volumes.switches.iter().any(|switch| switch.volume == link.volume && switch.from == link.from) {
            return Err(Error::Declined("this volume already leads on from that part of the level. Use another volume".into()));
        }
        Ok(())
    }

    pub(crate) fn add_bsp_link(&mut self, link: volumes::BspSwitch) -> Result<Vec<u8>> {
        self.check_bsp_link(link)?;
        let entry = link.entry();
        self.volume_blocks[VolumeKind::BspSwitch.slot()].entries.push(entry.clone());
        self.refresh_volumes();
        Ok(entry)
    }

    /// Append an entry to a volume block. Returns its index. A block that
    /// grows past its source size is written as a new copy on save.
    pub fn add_volume(&mut self, kind: VolumeKind, entry: Vec<u8>) -> Result<usize> {
        if let Some(why) = self.volume_refusal(kind) {
            return Err(Error::Declined(why));
        }
        let triggers = self.volume_block(VolumeKind::Trigger).len();
        self.check_volume_entry(kind, &entry, triggers)?;
        let block = &mut self.volume_blocks[kind.slot()];
        block.entries.push(entry);
        let index = block.len() - 1;
        self.refresh_volumes();
        Ok(index)
    }

    /// Undo [`Self::add_volume`]: drop the last entry, which must be `entry`.
    pub fn unadd_volume(&mut self, kind: VolumeKind, entry: &[u8]) -> Result<()> {
        let block = &mut self.volume_blocks[kind.slot()];
        if block.entries.last().map(Vec::as_slice) != Some(entry) {
            return Err(Error::Invalid("the added entry is no longer last"));
        }
        block.entries.pop();
        self.refresh_volumes();
        Ok(())
    }

    /// Swap-remove entry `index` of a volume block: the last entry moves
    /// into its slot, and the kill triggers and BSP switches that named a
    /// moved trigger volume follow it. Refused as
    /// [`Self::volume_remove_refusal`] says.
    pub fn remove_volume(&mut self, kind: VolumeKind, index: usize) -> Result<VolumeRemoved> {
        if let Some(why) = self.volume_remove_refusal(kind, index) {
            return Err(Error::Declined(why));
        }
        let block = &mut self.volume_blocks[kind.slot()];
        let last = block.len() - 1;
        let entry = block.entries.swap_remove(index);
        let mut repointed = Vec::new();
        let mut flocks = None;
        if kind == VolumeKind::Trigger && index != last {
            if !self.flocks.holders(last).is_empty() {
                flocks = Some(self.flocks().to_vec());
                self.flocks.repoint(last, index);
            }
            for holder in [VolumeKind::Kill, VolumeKind::BspSwitch] {
                let block = &mut self.volume_blocks[holder.slot()];
                for (i, e) in block.entries.iter_mut().enumerate() {
                    let v = volumes::named_volume(e);
                    if usize::try_from(v).ok() == Some(last) {
                        repointed.push((holder, i, v));
                        volumes::set_named_volume(e, index as i16);
                    }
                }
            }
        }
        self.refresh_volumes();
        Ok(VolumeRemoved {
            kind,
            index,
            entry,
            repointed,
            flocks,
        })
    }

    /// Undo [`Self::remove_volume`], byte for byte.
    pub fn unremove_volume(&mut self, removed: &VolumeRemoved) -> Result<()> {
        let block = &mut self.volume_blocks[removed.kind.slot()];
        if removed.index > block.len() {
            return Err(Error::Declined(format!(
                "no {} {}",
                removed.kind.noun(),
                removed.index
            )));
        }
        if removed.index == block.len() {
            block.entries.push(removed.entry.clone());
        } else {
            let moved = std::mem::replace(&mut block.entries[removed.index], removed.entry.clone());
            block.entries.push(moved);
        }
        if let Some(flocks) = &removed.flocks {
            self.set_flocks(flocks.clone())?;
        }
        for &(holder, i, v) in removed.repointed.iter().rev() {
            if let Some(e) = self.volume_blocks[holder.slot()].entries.get_mut(i) {
                volumes::set_named_volume(e, v);
            }
        }
        self.refresh_volumes();
        Ok(())
    }

    /// Why entries of a block may not be removed, if they may not.
    pub fn remove_refusal(&self, kind: BlockKind) -> Option<&'static str> {
        layout::block(kind).remove_refusal
    }

    /// Swap-remove an element: the last element moves into its slot and
    /// the count drops by one. Returns what [`Self::unremove`] needs.
    pub fn remove(&mut self, kind: BlockKind, index: usize) -> Result<Removed> {
        self.remove_with_rev(kind, index, None)
    }

    pub(crate) fn remove_with_rev(
        &mut self,
        kind: BlockKind,
        index: usize,
        replay: Option<LayoutChange>,
    ) -> Result<Removed> {
        if let Some(why) = self.remove_refusal(kind) {
            return Err(Error::Refused(why));
        }
        if index >= self.block(kind).len() {
            return Err(Error::NoEntry(kind, index));
        }
        if kind == BlockKind::DeviceGroups
            && let Some(why) = self.device_group_remove_refusal(index)
        {
            return Err(Error::Declined(why));
        }
        let block = self.block_mut(kind);
        let last = block.len() - 1;
        let ty = block.def.object_type;
        let entry = block.entries.swap_remove(index);
        let id = block.ids.swap_remove(index);
        let layout = block.change_layout(replay);
        let before_appends = std::mem::take(&mut block.before_appends);
        // Names point at placements by (type, index): the removed one's
        // name now names nothing, the moved one's follows it.
        let mut renamed = Vec::new();
        if let Some(ty) = ty {
            for n in 0..self.names.len() {
                let Some((t, p)) = self.names.target(n) else {
                    continue;
                };
                if t != ty || p < 0 {
                    continue;
                }
                let to = if p as usize == index {
                    -1
                } else if p as usize == last {
                    index as i16
                } else {
                    continue;
                };
                renamed.push((n, p));
                self.names.set_placement(n, to);
            }
        }
        let regrouped = if kind == BlockKind::DeviceGroups && index != last {
            self.repoint_groups(last, index)?
        } else {
            Vec::new()
        };
        Ok(Removed {
            kind,
            index,
            entry,
            id,
            renamed,
            regrouped,
            layout,
            before_appends,
        })
    }

    /// Scenario object names that name entry `index` of a placement block.
    pub fn names_of(&self, kind: BlockKind, index: usize) -> Vec<usize> {
        let Some(ty) = layout::block(kind).object_type else {
            return Vec::new();
        };
        (0..self.names.len())
            .filter(|&n| self.names.target(n) == Some((ty, index as i16)))
            .collect()
    }

    /// Whether something is kept of the removed entry beside its bytes: its
    /// script name, its area or its mark. [`Self::unremove`] brings those
    /// back, and adding the bytes again does not.
    pub(crate) fn removed_held_more(&self, removed: &Removed) -> bool {
        removed.renamed.iter().any(|&(_, was)| usize::try_from(was).is_ok_and(|was| was == removed.index))
            || self.areas.contains_key(&removed.id)
            || self.labels.contains_key(&removed.id)
    }

    /// Undo [`Self::remove`]: the moved element returns to the end and the
    /// removed one to its slot, byte for byte.
    pub fn unremove(&mut self, removed: &Removed) -> Result<()> {
        let block = self.block_mut(removed.kind);
        if removed.index > block.len() {
            return Err(Error::NoEntry(removed.kind, removed.index));
        }
        // unremove can also be applied to a different layout outside History.
        let id = if block.layout_rev != removed.layout.after && block.ids.contains(&removed.id) {
            PlacementId::Added(next_layout_rev())
        } else {
            removed.id
        };
        if removed.index == block.len() {
            block.ids.push(id);
            block.entries.push(removed.entry.clone());
        } else {
            let last_id = std::mem::replace(&mut block.ids[removed.index], id);
            block.ids.push(last_id);
            let moved = std::mem::replace(&mut block.entries[removed.index], removed.entry.clone());
            block.entries.push(moved);
        }
        if block.layout_rev == removed.layout.after {
            block.layout_rev = removed.layout.before;
            block.before_appends.clone_from(&removed.before_appends);
        } else {
            // Applied to another layout, this insertion creates new slots.
            block.layout_rev = next_layout_rev();
            block.before_appends.clear();
        }
        for &(n, p) in removed.renamed.iter().rev() {
            self.names.set_placement(n, p);
        }
        // The moved group is last again.
        let last = self.block(removed.kind).len() - 1;
        self.point_groups(&removed.regrouped, last)
    }

    /// Why entries may not be added to a block, if they may not.
    pub fn add_refusal(&self, kind: BlockKind) -> Option<&'static str> {
        let def = layout::block(kind);
        if let Some(why) = def.add_refusal {
            return Some(why);
        }
        let b = self.block(kind);
        if def.max_count.is_some_and(|m| b.len() >= m) {
            return Some("the block is at the engine's entry limit");
        }
        None
    }

    /// Append an element (exactly one stride of bytes). Returns its index.
    /// A block that grows past its source size is written as a new copy at
    /// the end of the metadata on save.
    pub fn add(&mut self, kind: BlockKind, entry: Vec<u8>) -> Result<usize> {
        self.add_with_rev(kind, entry, None).map(|(index, _)| index)
    }

    pub(crate) fn add_with_rev(
        &mut self,
        kind: BlockKind,
        entry: Vec<u8>,
        replay: Option<LayoutChange>,
    ) -> Result<(usize, LayoutChange)> {
        let def = layout::block(kind);
        if def.add_refusal.is_none()
            && let Some(max) = def.max_count.filter(|&m| self.block(kind).len() >= m)
        {
            // Name the block and its limit: a caller adding many entries
            // (a converter, say) reports which block is full.
            return Err(Error::Declined(format!(
                "the {} block is at the engine's entry limit ({max} entries)",
                def.label
            )));
        }
        if let Some(why) = self.add_refusal(kind) {
            return Err(Error::Refused(why));
        }
        let block = self.block_mut(kind);
        if entry.len() != block.def.stride as usize {
            return Err(Error::Invalid("entry is not one element long"));
        }
        block.entries.push(entry);
        let layout = block.change_layout(replay);
        block.ids.push(PlacementId::Added(layout.after));
        block.before_appends.push(layout.before);
        Ok((block.len() - 1, layout))
    }

    /// Undo [`Self::add`]: drop the last element, which must be `entry`.
    pub fn unadd(&mut self, kind: BlockKind, entry: &[u8]) -> Result<()> {
        let block = self.block_mut(kind);
        if block.entries.last().map(Vec::as_slice) != Some(entry) {
            return Err(Error::Invalid("the added entry is no longer last"));
        }
        block.entries.pop();
        block.ids.pop();
        block.layout_rev = block.before_appends.pop().unwrap_or_else(next_layout_rev);
        Ok(())
    }

    /// A new element for a block: a copy of element `like` if given (a
    /// device group's without its name, which is one group's), else a
    /// zeroed element whose palette index is the palette's first entry
    /// (when it has one) and whose name index is -1. A fresh object
    /// placement has the header every one on the disc has: an ID of its
    /// own, its object type, the editor as its source and no folder. A
    /// fresh device is in no device group. A fresh netgame flag is in play
    /// ([`flag_rules`]), a fresh item spawner and starting equipment are in
    /// every game type, and their references are null. The position, when
    /// given, is written to the position field.
    pub fn new_entry(
        &self,
        kind: BlockKind,
        like: Option<usize>,
        position: Option<[f32; 3]>,
    ) -> Result<Vec<u8>> {
        let block = self.block(kind);
        let mut entry = match like {
            Some(i) => {
                let mut e = block.entry(i).ok_or(Error::NoEntry(kind, i))?.to_vec();
                if kind == BlockKind::DeviceGroups {
                    e[..layout::DEVICE_GROUP_NAME].fill(0);
                }
                e
            }
            None => {
                let mut e = vec![0; block.def.stride as usize];
                if let Some(f) = block.def.role(Role::PaletteIndex) {
                    let first: i16 = if block.palette.is_empty() { -1 } else { 0 };
                    let o = f.offset as usize;
                    e[o..o + 2].copy_from_slice(&first.to_le_bytes());
                }
                if let Some(f) = block.def.field("name index") {
                    let o = f.offset as usize;
                    e[o..o + 2].copy_from_slice(&(-1i16).to_le_bytes());
                }
                if let Some(ty) = block.def.object_type {
                    // The palette selects the model, not the object's runtime
                    // type. Zero here is a biped from the structure BSP.
                    self.object_ids().give(&mut e)?;
                    e[0x2e] = ty as u8;
                    e[0x2f] = 1; // editor
                    e[0x32..0x34].copy_from_slice(&(-1i16).to_le_bytes()); // no folder
                }
                if kind == BlockKind::LightFixtures {
                    // As every light on the disc: no BSP of origin and no
                    // folder, and the type and ID of no object.
                    for at in [0x2c, 0x32] {
                        e[at..at + 2].copy_from_slice(&(-1i16).to_le_bytes());
                    }
                    // The shape most of them have. Zero would be a light of
                    // no size once the row's own shape is turned on.
                    for (name, v) in [("width", 1.0f32), ("height scale", 1.0), ("field of view", 1f32.to_radians())] {
                        if let Some(f) = block.def.field(name) {
                            let o = f.offset as usize;
                            e[o..o + 4].copy_from_slice(&v.to_le_bytes());
                        }
                    }
                }
                if kind == BlockKind::NetgameFlags {
                    flag_rules::give(&mut e);
                }
                layout::game_types::give(kind, &mut e);
                for f in block.def.fields.iter().filter(|f| devices::is_group_field(f)) {
                    let o = f.offset as usize;
                    e[o..o + 2].copy_from_slice(&(-1i16).to_le_bytes());
                }
                e
            }
        };
        if let (Some(p), Some(f)) = (position, block.def.role(Role::Position)) {
            if !p.iter().all(|x| x.is_finite()) {
                return Err(Error::Value(f.name, "must be finite"));
            }
            let o = f.offset as usize;
            for (k, x) in p.iter().enumerate() {
                entry[o + 4 * k..o + 4 * k + 4].copy_from_slice(&x.to_le_bytes());
            }
        }
        Ok(entry)
    }

    /// The tag an element places: its palette entry, or its item reference
    /// (netgame and starting equipment).
    pub fn object_tag(&self, kind: BlockKind, index: usize) -> Option<TagRef> {
        let block = self.block(kind);
        if let Some(f) = block.def.role(Role::PaletteIndex) {
            self.get(kind, index, f.name)
                .ok()
                .and_then(Value::as_int)
                .and_then(|i| usize::try_from(i).ok())
                .and_then(|i| block.palette.get(i).copied())
        } else {
            block
                .def
                .fields
                .iter()
                .find(|f| f.ty == FieldType::TagRef)
                .and_then(|f| match self.get(kind, index, f.name) {
                    Ok(Value::Tag(r)) => Some(r),
                    _ => None,
                })
        }
    }

    /// A short label for an element: the base name of its palette tag or
    /// item reference (from the map's own tag names), a device group's own
    /// name, else its index.
    pub fn label(&self, kind: BlockKind, index: usize) -> String {
        let name = match kind {
            BlockKind::DeviceGroups => self.device_group_name(index),
            _ => self
                .object_tag(kind, index)
                .and_then(|r| self.tag_name(r.id)),
        };
        match name {
            Some(name) => format!("{index}: {name}"),
            None => format!("{index}"),
        }
    }

    /// The base name (after the last backslash) of a tag, if the map has names.
    pub fn tag_name(&self, id: TagId) -> Option<&str> {
        let name = self.tag_path(id)?;
        Some(name.rsplit('\\').next().unwrap_or(name))
    }

    /// The whole path of a tag, if the map has names.
    pub fn tag_path(&self, id: TagId) -> Option<&str> {
        self.tags.get(&id)?.name.as_deref()
    }
}

/// Push one patch per contiguous run of bytes that differ between
/// `now[i]` and `was[i]`, for the elements both have.
fn diff_into(
    out: &mut Vec<(u32, Vec<u8>)>,
    address: u32,
    stride: u32,
    now: &[Vec<u8>],
    was: &[Vec<u8>],
) {
    for (i, (now, was)) in now.iter().zip(was).enumerate() {
        let base = address + i as u32 * stride;
        let mut k = 0;
        while k < now.len() {
            if now[k] == was[k] {
                k += 1;
                continue;
            }
            let s = k;
            while k < now.len() && now[k] != was[k] {
                k += 1;
            }
            out.push((base + s as u32, now[s..k].to_vec()));
        }
    }
}

/// The family of a netgame flag type whose identifiers are counted
/// together: a teleporter's two ends (7 and 8) share their channels; any
/// other type is its own.
pub fn flag_family(ty: i64) -> i64 {
    if ty == 8 { 7 } else { ty }
}

pub(crate) fn read_field(entry: &[u8], def: &FieldDef) -> Value {
    let o = def.offset as usize;
    match def.ty {
        FieldType::U8 => Value::Int(entry[o].into()),
        FieldType::I16 => Value::Int(i16::from_le_bytes([entry[o], entry[o + 1]]).into()),
        FieldType::U16 => Value::Int(u16::from_le_bytes([entry[o], entry[o + 1]]).into()),
        FieldType::U32 => Value::Int(u32_at(entry, o).into()),
        FieldType::F32 => Value::Float(f32_at(entry, o)),
        FieldType::Vec3 => {
            Value::Vec3([f32_at(entry, o), f32_at(entry, o + 4), f32_at(entry, o + 8)])
        }
        FieldType::TagRef => Value::Tag(TagRef::decode(&entry[o..o + 8])),
    }
}

fn encode_field(def: &FieldDef, value: Value) -> Result<Vec<u8>> {
    Ok(match (def.ty, value) {
        (FieldType::U8, Value::Int(v)) => vec![v as u8],
        (FieldType::I16 | FieldType::U16, Value::Int(v)) => (v as u16).to_le_bytes().to_vec(),
        (FieldType::U32, Value::Int(v)) => (v as u32).to_le_bytes().to_vec(),
        (FieldType::F32, Value::Float(v)) => v.to_le_bytes().to_vec(),
        (FieldType::Vec3, Value::Vec3(v)) => v.iter().flat_map(|x| x.to_le_bytes()).collect(),
        (FieldType::TagRef, Value::Tag(r)) => r.encode().to_vec(),
        _ => return Err(Error::Value(def.name, "wrong value type")),
    })
}
