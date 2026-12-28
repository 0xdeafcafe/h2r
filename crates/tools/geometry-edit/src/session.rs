//! `GeometrySession`: the open targets, their meshes with snapshot undo,
//! the op log, write classes and the patches a save writes
//! (docs/tools/mesh-edit/modeling-targets.md, "The session and the save").

use tags::bytes::u32_at;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{Read, Seek};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use collision_build::coll;
use collision_build::from_render::{FromRender, from_render};
use editor_core::UndoStack;
use map::{AddressSpace, FourCC, Map, RawPointer, ResourceFile, TagId};
use mesh_edit::{Export, Mesh, MeshError, MeshOp, OpResult, PolygonFace, dirty, face_flags};
use tags::geometry::{Compression, RawSource, TagView, VertexKind};
use tags::geometry_write::{SectionData, changed_runs, quantize};
use tags::model::{MODEL_SECTION, RenderModelGeometry};
use tags::structure::{
    BUCKET_FLAG_PATCHED, InstancedGeometryDefinition, InstancedGeometryInstance, Lightmap,
    STRUCTURE_SECTION, StructureRender,
};

use crate::coll_target::CollSource;
use level_geo::store::StructureSections;
use crate::grow::{self, Grown};
use crate::import::section_source;
use crate::level_collision::{GROWN_ALIGN, GrownBlock, LevelEdit};
use crate::level_rebuild::{self, LevelChange, StructureLevel};
use crate::live::LiveCollision;
use crate::material_list;
use collision_build::rebuild::{SectionEdit, Tri};
use crate::skin::{self, Reskin};
use crate::target::{Target, TargetKind};
use crate::write::{SectionSource, block_runs, rewrite, rewrites_untouched, whole_block};

/// Alignment of an appended section block in the file (`map::build` places
/// local raw resources at least 0x200-aligned, docs/formats/map/map-builder.md).
pub const RAW_ALIGN: u32 = 0x200;
/// Offset of the block info in a structure record (after the 0x28-byte
/// section info) and in a model section record.
const STRUCTURE_BLOCK_INFO: usize = 0x28;
pub(crate) const MODEL_BLOCK_INFO: usize = 0x38;
/// Model section record stride, and a permutation's (`ModePermutation`,
/// LOD section indices at `+4`).
pub(crate) const MODEL_SECTION_RECORD: usize = 0x5c;
const PERMUTATION_RECORD: usize = 0x10;
/// The texture coordinates' part of a render model's compression box, after
/// the positions' (`render_model_compression_info`).
const BOX_TEXCOORD: u32 = 0x18;
/// The sky tag's render model reference datum (`sky +0x4`).
const SKY_MODEL_DATUM: usize = 0x4;

/// Why the session could not do something.
#[derive(Debug)]
pub enum Error {
    Tags(tags::Error),
    Map(map::Error),
    /// The target does not exist in the map, or has no raw block.
    NoTarget(String),
    /// The target is not open (`geometry.open` first).
    NotOpen(String),
    /// An op failed; nothing changed.
    Mesh(MeshError),
    /// An op list failed at this index; nothing changed.
    Op(usize, MeshError),
    /// A save cannot write the edit: the target and why.
    Refused {
        target: String,
        reason: String,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Tags(e) => write!(f, "{e}"),
            Error::Map(e) => write!(f, "{e}"),
            Error::NoTarget(t) => write!(f, "no geometry target {t} in this map"),
            Error::NotOpen(t) => write!(f, "{t} is not open: geometry.open it first"),
            Error::Mesh(e) => write!(f, "{e}"),
            Error::Op(i, e) => write!(f, "op {i}: {e}"),
            Error::Refused { target, reason } => write!(f, "{target}: {reason}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<tags::Error> for Error {
    fn from(e: tags::Error) -> Self {
        Error::Tags(e)
    }
}
impl From<map::Error> for Error {
    fn from(e: map::Error) -> Self {
        Error::Map(e)
    }
}

/// The write class of a target's edit (docs/tools/mesh-edit/modeling-targets.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteClass {
    /// Nothing a save would write.
    Unchanged,
    /// No count changes: fixed patches of the vertices and bounds. A model
    /// section whose block is in another cache has the block copied into
    /// the map with them ([`own_writes`]).
    InPlace,
    /// A count changed: a new raw block appended to the map, and the
    /// owner's block info, counts and bounds pointed at it.
    Grown,
    /// A collision BSP compiled again: its blocks patched where the count
    /// holds, else grown in the ordinary metadata.
    GrownBlocks,
}

impl WriteClass {
    pub const fn name(self) -> &'static str {
        match self {
            WriteClass::Unchanged => "unchanged",
            WriteClass::InPlace => "in_place",
            WriteClass::Grown => "grown_raw",
            WriteClass::GrownBlocks => "grown_blocks",
        }
    }
}

/// A fixed-size patch of tag bytes at a virtual address: in the ordinary
/// metadata (`space` `None`) or a BSP region.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegionWrite {
    pub space: Option<AddressSpace>,
    pub address: u32,
    pub bytes: Vec<u8>,
    /// The bytes the map holds there, as long as `bytes`: what a live
    /// write sends as `was`, and what undo sends back
    /// (docs/apps/studio/realtime-edits.md, "The editor").
    pub was: Vec<u8>,
}

/// A fixed-size patch inside a local raw block
/// (`map::MapEditor::patch_raw`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawWrite {
    /// The section whose block this is: a live write's owner (a model's
    /// sections quantised again name their own section, not the edited one).
    pub owner: Target,
    pub block: RawPointer,
    pub block_size: u32,
    pub offset: u32,
    pub bytes: Vec<u8>,
    /// The block's bytes there in the map, as long as `bytes`.
    pub was: Vec<u8>,
}

/// A grown section's new raw block (`map::MapEditor::append_raw`) and the
/// fixed-size tag writes that only hold with it.
///
/// A save appends `bytes`, writes the new raw pointer word at `pointer`
/// (the owner's block info `+0`), then `writes`. The live path sends the
/// same bytes in the same order (docs/apps/studio/realtime-edits.md,
/// "Geometry"): `edit.raw.append` with `bytes` and `align`, then one
/// `edit.batch` with the pointer word it returned and `writes`, evicting
/// `target`'s section. The old block stays in the file, unreferenced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawAppend {
    pub target: Target,
    pub bytes: Vec<u8>,
    pub align: u32,
    /// The block info's raw pointer word: ordinary metadata (`space`
    /// `None`) or a BSP region.
    pub pointer_space: Option<AddressSpace>,
    pub pointer_address: u32,
    /// The block the pointer named before.
    pub old: RawPointer,
    pub old_size: u32,
    /// Block info sizes and resource entries, section counts, part and
    /// cluster bounds: the runs that change.
    pub writes: Vec<RegionWrite>,
    /// It holds only with a grown tag block too (a longer resource table),
    /// so a running game takes it on a reload.
    pub reload: bool,
}

/// What a save writes for the session's edits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Patches {
    pub tags: Vec<RegionWrite>,
    pub raw: Vec<RawWrite>,
    /// Grown sections' new blocks, in target order.
    pub appended: Vec<RawAppend>,
    /// Tag blocks with a new element count, appended to the ordinary
    /// metadata with their pairs pointed there (a recompiled `coll` BSP).
    pub grown: Vec<GrownBlock>,
    /// The tag each `grown` block belongs to, index for index: the
    /// structure whose portals or level grew, or the `coll` BSP's tag. A
    /// session with several BSPs open grows blocks in more than one.
    pub grown_tags: Vec<TagId>,
    /// The writes hold the game's geometry where nobody changed it: a block
    /// copied from another cache, vertices written again because the box or
    /// the bones round them changed, or collision compiled again
    /// ([`GeometrySession::compiles_collision`]). Any other edit of a model's
    /// part holds what was changed, and the patch copies the rest from the
    /// map. It is said of the kind of edit, for where there is no patch to
    /// look in; [`crate::held`] says it of a patch. What is saved with these
    /// is built from the disc (docs/apps/studio/structure-pack.md, "Built
    /// from your disc").
    pub from_disc: bool,
}

impl Patches {
    /// Each grown block with the tag that owns it.
    pub fn grown_owned(&self) -> impl Iterator<Item = (TagId, &GrownBlock)> {
        debug_assert_eq!(self.grown.len(), self.grown_tags.len());
        self.grown_tags.iter().copied().zip(&self.grown)
    }

    fn push_grown(&mut self, tag: TagId, grown: Vec<GrownBlock>) {
        self.grown_tags.extend(std::iter::repeat_n(tag, grown.len()));
        self.grown.extend(grown);
    }

    pub fn is_empty(&self) -> bool {
        self.tags.is_empty() && self.raw.is_empty() && self.appended.is_empty() && self.grown.is_empty()
    }
    /// Bytes written.
    pub fn len(&self) -> usize {
        self.tags.iter().map(|w| w.bytes.len()).sum::<usize>()
            + self.raw.iter().map(|w| w.bytes.len()).sum::<usize>()
            + self
                .appended
                .iter()
                .map(|a| a.bytes.len() + 4 + a.writes.iter().map(|w| w.bytes.len()).sum::<usize>())
                .sum::<usize>()
            + self.grown.iter().map(|g| g.bytes.len() + 4).sum::<usize>()
    }
}

/// What `geometry.open` answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenInfo {
    pub verts: usize,
    pub edges: usize,
    pub faces: usize,
    /// Source vertices welded into others at the same position.
    pub welded: usize,
    /// Source triangles kept as they are (not faces).
    pub passthrough: usize,
    pub local: bool,
}

/// `geometry.check` for one target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub target: Target,
    pub class: WriteClass,
    pub verts: usize,
    pub faces: usize,
    /// Faces whose baked light no longer fits them.
    pub lightmap_stale: usize,
    /// Vertices that stand elsewhere than in the source.
    pub moved: usize,
    /// Vertices that follow other bones, or by other shares, than in the
    /// source.
    pub weighed: usize,
    /// Why a save refuses this target's edit, if it does.
    pub refused: Option<String>,
    pub ops: usize,
}

/// Where a tag field lives, for its patch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FieldAt {
    space: Option<AddressSpace>,
    address: u32,
}

/// A section's owner record (a cluster, a definition, a model section) as
/// read, and its block info's resource entries: what a grown write
/// rewrites.
#[derive(Clone, Debug)]
struct RecordAt {
    at: FieldAt,
    bytes: Vec<u8>,
    /// Offset of the block info in the record.
    info: usize,
    resources_at: FieldAt,
    resources: Vec<u8>,
}

/// A render model's sections and box, shared by its open sections.
#[derive(Debug)]
struct ModelSource {
    tag: TagId,
    /// Each section, `None` when it has no block. The block can be in
    /// another cache ([`SectionSource::is_away`]).
    sections: Vec<Option<SectionSource>>,
    /// Each section's record.
    records: Vec<Option<RecordAt>>,
    compression: Option<Compression>,
    /// The position bounds' 24 bytes (`ModeCompression +0`).
    box_at: Option<FieldAt>,
    /// A sky tag draws this model (its parts as strips).
    sky: bool,
    /// Every permutation's record and LOD section indices (-1 = none).
    lods: Vec<(FieldAt, [i16; 6])>,
    /// Each section's node map (section-local node -> model node; empty
    /// is the identity), for copying skins between sections.
    node_maps: Vec<Vec<u8>>,
    /// The model bone each section without vertex bones follows.
    rigid: Vec<Option<u8>>,
    /// The model's bones at rest, or why they cannot be read.
    skeleton: Result<Vec<rig::Bone>, String>,
}

enum Source {
    Structure {
        section: SectionSource,
        /// Materials are shared by all sections of the structure.
        material_count: usize,
        /// A cluster's bounds (`+0x54`) and where they are.
        bounds: Option<([f32; 6], FieldAt)>,
        /// An instanced definition's placements.
        instances: Vec<(u32, InstancedGeometryInstance)>,
        /// The cluster's or definition's record.
        record: RecordAt,
        /// Why a lightmap bucket reaches the section, if one does.
        bucket_lit: Option<String>,
        /// Why the section is never written: the structure is a wide
        /// twin's, whose sections are its `wgeo` tag's
        /// ([`level_geo::store::WIDE_WRITE_REFUSAL`]).
        wide: Option<String>,
        /// A cluster's structure: its level collision, portals and
        /// pathfinding, or why they could not be read. `None` for an
        /// instanced definition.
        level: Option<Result<Arc<StructureLevel>, String>>,
    },
    Model {
        model: Arc<ModelSource>,
        section: usize,
        local: bool,
    },
    /// A `coll` tag's BSP `index` (its blocks and slots as read).
    Coll { source: Arc<CollSource>, index: usize },
}

/// What the sections of one structure BSP share when opened together.
struct StructShared {
    render: StructureRender,
    /// Its sections: a wide twin's are its `wgeo` tag's.
    sections: StructureSections,
    bytes: Vec<u8>,
    lit: LitSets,
    level: Result<Arc<StructureLevel>, String>,
}

/// One open target: its source and the mesh as imported.
struct Opened {
    target: Target,
    name: String,
    source: Source,
    original: Arc<Mesh>,
    /// Why the map cannot take new raw data, if it cannot
    /// (`map::Map::raw_append_refusal`).
    no_append: Option<String>,
}

/// A target read off a session ([`GeometrySession::read_target`]), on
/// another thread for one: what [`GeometrySession::open_read`] opens
/// without touching a file.
pub struct TargetRead(Opened);

impl TargetRead {
    pub fn target(&self) -> Target {
        self.0.target
    }
}

/// A structure read a few targets at a time, for a window that reads on its
/// own thread. [`GeometrySession::read_structure`] reads one whole.
pub struct StructureReader {
    wanted: Vec<Target>,
    shared: Option<Arc<StructShared>>,
    read: Vec<TargetRead>,
}

/// What [`StructureReader::read`] read, for [`StructureReader::take`].
pub struct StructurePart {
    shared: Option<Arc<StructShared>>,
    read: Vec<TargetRead>,
}

impl StructureReader {
    /// Structure `tag`'s clusters and, with `instances`, its definitions.
    pub fn new<R: Read + Seek>(map: &mut Map<R>, tag: TagId, instances: bool) -> Result<Self, Error> {
        Ok(Self { wanted: GeometrySession::structure_targets(map, tag, instances)?, shared: None, read: Vec::new() })
    }

    /// How many targets are read, and how many there are.
    pub fn progress(&self) -> (usize, usize) {
        (self.read.len(), self.wanted.len())
    }

    /// The next `count` targets. The reader itself keeps nothing of them
    /// before [`Self::take`]: a page runs this over a disc whose bytes may
    /// not all be there yet, and drops what it made then.
    pub fn read<R: Read + Seek>(&self, map: &mut Map<R>, raw: &mut dyn RawSource, count: usize) -> Result<StructurePart, Error> {
        let session = GeometrySession::default();
        let mut shared = self.shared.clone();
        // Every target is tried, whatever one says: one run finds which
        // bytes of the disc all of them need.
        let next = self.wanted.iter().skip(self.read.len()).take(count);
        let reads: Vec<_> = next.map(|t| session.read_in(map, raw, *t, &mut shared).map(TargetRead)).collect();
        Ok(StructurePart { read: reads.into_iter().collect::<Result<_, _>>()?, shared })
    }

    /// Keep what [`Self::read`] read last.
    pub fn take(&mut self, part: StructurePart) {
        self.shared = part.shared;
        self.read.extend(part.read);
    }

    /// The targets, for [`GeometrySession::open_structure_read`].
    pub fn finish(self) -> Vec<TargetRead> {
        self.read
    }
}

/// The undone and redone state: every edited target's mesh and op log,
/// and the model sections used for their permutations' lower LODs. A
/// target without an entry is as imported.
#[derive(Clone, Default)]
struct State {
    edits: Vec<(Target, Arc<Mesh>, Arc<Vec<MeshOp>>)>,
    lower_lods: Vec<Target>,
    /// Each sculpted structure's rebuilt level, by structure tag.
    levels: Vec<(TagId, Arc<LevelChange>)>,
    /// Box additions are separate from a sculpt's rebuilt level. Both
    /// follow the mesh history, sharing immutable blocks across steps.
    boxes: BTreeMap<TagId, Arc<LevelEdit>>,
    /// Pieces snipped to instances, with their placements ([`surgery`]).
    snipped: Vec<surgery::Snipped>,
    /// The bones a section's weights name once an edit added some
    /// ([`rig`]): its own node map and then the new ones.
    bones: Vec<(Target, Arc<Vec<u8>>)>,
    /// The parts a plainer copy took from its near level because it had none
    /// that draws the same ([`GeometrySession::auto_lower_lods`]), numbered
    /// after its own.
    parts: Vec<(Target, Arc<Vec<Vec<u8>>>)>,
    /// The number of the step that made this state
    /// ([`GeometrySession::step_serial`]).
    step: u64,
    /// What that step did.
    what: &'static str,
}

impl State {
    fn get(&self, t: Target) -> Option<&(Target, Arc<Mesh>, Arc<Vec<MeshOp>>)> {
        self.edits.iter().find(|e| e.0 == t)
    }
}

/// What the first of `ops` that changes a mesh does to it: a selection
/// that leads an edit is not the edit.
fn did<'a>(ops: impl Iterator<Item = &'a MeshOp>) -> &'static str {
    let mut last = "change the mesh";
    for op in ops {
        last = op.does();
        if !op.only_selects() {
            break;
        }
    }
    last
}

/// The open targets of one map, with undo.
#[derive(Default)]
pub struct GeometrySession {
    opened: Vec<Opened>,
    /// A model's bones with their unsaved edits, over its file's
    /// ([`Self::set_bones`]).
    drafted: BTreeMap<TagId, Vec<rig::Bone>>,
    state: State,
    undo: UndoStack<State>,
    /// What the steps are numbered on ([`Self::share_steps`]).
    steps: Arc<AtomicU64>,
    /// The target the window shows in edit mode.
    pub active: Option<Target>,
    /// Bumps on every change of a mesh (undo included), for redraws.
    rev: u64,
    /// Structures whose level collision follows every surface edit of
    /// their clusters, not only a sculpt stroke ([`bsp_step`]).
    in_step: Vec<TagId>,
    /// A merged run (a drag) on a cluster in step: its level is rebuilt
    /// when the run is sealed ([`Self::seal`]).
    pending_level: Option<Target>,
    /// Why the last sealed run was taken back, until read
    /// ([`Self::take_refusal`]).
    refusal: Option<String>,
    /// [`Self::classify`]'s answer per target, valid while the mesh it was
    /// made from is the one the target still has: a whole BSP's hundred
    /// clusters are exported once, and an edit exports only what it
    /// touched.
    classified: Mutex<Vec<(Target, Weak<Mesh>, Arc<Classified>)>>,
    /// The edges the last refused surgery would have opened
    /// ([`surgery`]), for the World to draw.
    surgery_refusal: Option<mesh_edit::seal::Seal>,
    /// Render models a map's save writes nothing of ([`Self::set_apart`]).
    apart: Vec<TagId>,
    /// The materials each structure's list gains with the save
    /// ([`Self::add_material`]).
    materials: BTreeMap<TagId, Vec<material_list::Element>>,
}

/// What [`GeometrySession::classify`] works out for one mesh.
type Classified = (WriteClass, Option<String>, Export);

fn field_at<R: Read + Seek>(map: &Map<R>, space: AddressSpace, address: u32) -> FieldAt {
    FieldAt {
        space: (Some(space) != map.metadata_space()).then_some(space),
        address,
    }
}

fn floats(f: &[f32]) -> Vec<u8> {
    f.iter().flat_map(|v| v.to_bits().to_le_bytes()).collect()
}

/// The patches of one field: the runs where `new` differs from `old`.
fn field_writes(at: FieldAt, old: &[f32], new: &[f32], out: &mut Vec<RegionWrite>) {
    diff_writes(at, &floats(old), &floats(new), out);
}

/// The patches of a byte range at `at`: the runs where `new` differs from
/// `old`.
fn diff_writes(at: FieldAt, old: &[u8], new: &[u8], out: &mut Vec<RegionWrite>) {
    for (offset, bytes) in changed_runs(old, new) {
        let was = old[offset..offset + bytes.len()].to_vec();
        out.push(RegionWrite {
            space: at.space,
            address: at.address + offset as u32,
            bytes,
            was,
        });
    }
}

fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}
fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
/// `len` bytes at `address` of `space`.
fn read_at<R: Read + Seek>(
    map: &mut Map<R>,
    space: AddressSpace,
    address: u32,
    len: usize,
) -> Result<Vec<u8>, Error> {
    let at = space.translate(address, len as u32)?;
    Ok(map.read_file_range(at, len as u64)?)
}

/// The record of `len` bytes at `address`, its block info at `info`.
fn record_at<R: Read + Seek>(
    map: &mut Map<R>,
    space: AddressSpace,
    address: u32,
    len: usize,
    info: usize,
) -> Result<RecordAt, Error> {
    let bytes = read_at(map, space, address, len)?;
    let count = u32_at(&bytes, info + 0x10) as usize;
    let table = u32_at(&bytes, info + 0x14);
    let resources = if count == 0 {
        Vec::new()
    } else {
        read_at(map, space, table, count * tags::geometry::BlockResource::SIZE)?
    };
    Ok(RecordAt {
        at: field_at(map, space, address),
        bytes,
        info,
        resources_at: field_at(map, space, table),
        resources,
    })
}

/// Which sections of one structure a patched lightmap bucket lights, by
/// the order of their vertices: those keep their vertex count and order
/// (docs/tools/mesh-edit/modeling-targets.md, "Structure BSP render
/// geometry"). A definition is lit through its placements' references. A
/// cluster never is: its section has its own lightmap coordinates, and the
/// engine takes `cluster_bucket_refs` for object records alone
/// (docs/engine/native-render/world/native-world.md, "Where `v5` and `v6`
/// come from"). Read once, for every section a whole BSP opens.
#[derive(Clone, Debug, Default)]
struct LitSets {
    /// The lightmap does not read: nothing is known.
    unreadable: bool,
    /// The definitions a bucket reaches through their placements.
    definitions: Vec<u32>,
}

fn lit_sets<R: Read + Seek>(map: &mut Map<R>, tag: TagId, render: &StructureRender) -> LitSets {
    let lightmap = (|| -> Option<TagId> {
        let scenario = map.scenario()?.clone();
        let location = scenario.location?;
        let bytes = map.read_tag_bytes(scenario.id).ok()?;
        let view = TagView::new(&bytes, location.address);
        let entries = view.block(view.at(0, 0x218).ok()?, 0x210, 0x44).ok()?;
        entries
            .into_iter()
            .find(|e| TagId(u32_at(e, 0x14)) == tag)
            .map(|e| TagId(u32_at(e, 0x1c)))
            .filter(|&id| id != TagId::NULL)
    })();
    let Some(lightmap) = lightmap else {
        return LitSets::default();
    };
    let Ok(lightmap) = Lightmap::read(map, lightmap) else {
        return LitSets { unreadable: true, ..LitSets::default() };
    };
    let Some(group) = lightmap.groups.iter().find(|g| g.structure_checksum == render.checksum) else {
        return LitSets::default();
    };
    let flagged = |bucket: u16| {
        group
            .buckets
            .get(usize::from(bucket))
            .is_some_and(|b| b.flags & BUCKET_FLAG_PATCHED != 0)
    };
    let reached = |r: &tags::structure::BucketReference| {
        flagged(r.bucket) && r.section_offsets.iter().any(Option::is_some)
    };
    let mut definitions: Vec<u32> = render
        .instances
        .iter()
        .enumerate()
        .filter(|(k, _)| group.instance_bucket_refs.get(*k).is_some_and(reached))
        .map(|(_, p)| p.definition as u32)
        .collect();
    definitions.sort_unstable();
    definitions.dedup();
    LitSets { unreadable: false, definitions }
}

/// Why `t` keeps its vertex count and order, when it does.
fn lit_of(l: &LitSets, t: Target) -> Option<String> {
    if t.kind != TargetKind::InstanceDef {
        return None;
    }
    if l.unreadable {
        return Some("its lightmap does not read, so its bucket lighting is unknown".into());
    }
    l.definitions.contains(&t.index).then(|| {
        "a lightmap bucket lights its vertices by their order, so its vertex count and order stay".into()
    })
}

/// The raw patches of `owner`'s section, each with the source bytes it
/// replaces.
fn raw_writes(
    owner: Target,
    src: &SectionSource,
    runs: Vec<(usize, Vec<u8>)>,
    out: &mut Vec<RawWrite>,
) {
    for (offset, bytes) in runs {
        let was = src.bytes[offset..offset + bytes.len()].to_vec();
        out.push(RawWrite {
            owner,
            block: src.block,
            block_size: src.block_size,
            offset: offset as u32,
            bytes,
            was,
        });
    }
}

impl GeometrySession {
    pub fn new() -> Self {
        Self::default()
    }

    /// Forget every target and step (a newly opened map).
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The render models whose shapes are kept somewhere else than in the
    /// map: one made of a mesh file is written in that file. They open and
    /// are edited as any other, and no write of a save or to a running game
    /// is of them.
    pub fn set_apart(&mut self, models: Vec<TagId>) {
        self.apart = models;
    }

    /// Puts a material after those structure `tag` lists: a face can wear it
    /// from now on, and a save makes the list longer
    /// ([`material_list::lengthen`]) while a face does. It is no step.
    pub fn add_material(&mut self, tag: TagId, element: material_list::Element) {
        self.materials.entry(tag).or_default().push(element);
    }

    /// Takes back all but the first `keep` materials added to structure
    /// `tag`'s list, whose edit was refused.
    pub fn keep_materials(&mut self, tag: TagId, keep: usize) {
        if let Some(added) = self.materials.get_mut(&tag) {
            added.truncate(keep);
        }
    }

    /// The materials added to structure `tag`'s list.
    pub fn added_materials(&self, tag: TagId) -> &[material_list::Element] {
        self.materials.get(&tag).map_or(&[], Vec::as_slice)
    }

    /// Of those, the ones a save writes: up to the last a face wears, so
    /// each keeps its number.
    pub fn worn_materials(&self) -> Vec<(TagId, &[material_list::Element])> {
        let worn = |tag: TagId, added: &[material_list::Element]| {
            let of = self.opened.iter().filter(|o| o.target.tag == tag).filter_map(|o| match &o.source {
                Source::Structure { material_count, .. } => Some((self.mesh(o.target)?, *material_count)),
                Source::Model { .. } | Source::Coll { .. } => None,
            });
            let past = of.flat_map(|(mesh, listed)| {
                let worn = mesh.face_ids().map(move |f| mesh.face_material(f)).filter(|&m| m != u16::MAX);
                worn.map(move |m| (usize::from(m) + 1).saturating_sub(listed))
            });
            past.max().unwrap_or(0).min(added.len())
        };
        let all = self.materials.iter().map(|(&tag, added)| (tag, &added[..worn(tag, added)]));
        all.filter(|(_, added)| !added.is_empty()).collect()
    }

    /// Whether `t` is of a model that is kept somewhere else.
    pub fn is_apart(&self, t: Target) -> bool {
        t.kind == TargetKind::ModeSection && self.apart.contains(&t.tag)
    }

    /// The open targets, in the order they were opened.
    pub fn open_targets(&self) -> Vec<Target> {
        self.opened.iter().map(|o| o.target).collect()
    }

    pub fn is_open(&self, t: Target) -> bool {
        self.opened.iter().any(|o| o.target == t)
    }

    /// The owning tag's name of an open target.
    pub fn name(&self, t: Target) -> Option<&str> {
        self.find(t).map(|o| o.name.as_str())
    }

    /// Changes on every mesh change, undo and redo included.
    pub fn rev(&self) -> u64 {
        self.rev
    }

    fn find(&self, t: Target) -> Option<&Opened> {
        self.opened.iter().find(|o| o.target == t)
    }

    /// Open `target` (reading its section through `raw`), and make it
    /// the active one. Opening an open target only makes it active.
    pub fn open<R: Read + Seek>(
        &mut self,
        map: &mut Map<R>,
        raw: &mut dyn RawSource,
        target: Target,
    ) -> Result<OpenInfo, Error> {
        if !self.is_open(target) {
            let opened = self.read(map, raw, target)?;
            self.opened.push(opened);
        }
        Ok(self.activate(target))
    }

    /// Read `target` with no session: what [`Self::open`] reads, for
    /// [`Self::open_read`] to open later.
    pub fn read_target<R: Read + Seek>(
        map: &mut Map<R>,
        raw: &mut dyn RawSource,
        target: Target,
    ) -> Result<TargetRead, Error> {
        Self::default().read(map, raw, target).map(TargetRead)
    }

    /// [`Self::open`] from a read made before. A target already open keeps
    /// its edits and only becomes the active one.
    pub fn open_read(&mut self, read: TargetRead) -> OpenInfo {
        let target = read.target();
        self.take_read(read);
        self.activate(target)
    }

    /// Hold `read`'s target, unless it is open. The open sections of one
    /// model share its source: the save groups them by it.
    fn take_read(&mut self, read: TargetRead) {
        let mut opened = read.0;
        if self.is_open(opened.target) {
            return;
        }
        if let Source::Model { model, .. } = &mut opened.source
            && let Some(shared) = self.model(opened.target.tag)
        {
            *model = shared;
        }
        self.opened.push(opened);
    }

    /// Make open target `target` the active one.
    fn activate(&mut self, target: Target) -> OpenInfo {
        self.active = Some(target);
        let o = self.find(target).expect("just opened");
        let mesh = self.mesh(target).expect("open");
        let (verts, edges, faces) = mesh.counts();
        // A collision BSP is a mesh built face by face: nothing welded.
        let (welded, passthrough) = o.original.source().map_or((0, 0), |source| {
            (
                source.positions.len().saturating_sub(o.original.vert_count()),
                source.triangles.len().saturating_sub(o.original.face_count()),
            )
        });
        OpenInfo {
            verts,
            edges,
            faces,
            welded,
            passthrough,
            local: self.is_local(target),
        }
    }

    /// Open every cluster of structure `tag` (and with `instances`, every
    /// instanced definition that has a raw block) as ONE whole-BSP edit:
    /// the structure's render data, level and lightmap sets are read once,
    /// not once per cluster. Targets already open keep their edits. The
    /// first one opened is not made active (a whole BSP has no one active
    /// cluster). Returns the structure's open targets, in file order.
    pub fn open_structure<R: Read + Seek>(
        &mut self,
        map: &mut Map<R>,
        raw: &mut dyn RawSource,
        tag: TagId,
        instances: bool,
    ) -> Result<Vec<Target>, Error> {
        let wanted = Self::structure_targets(map, tag, instances)?;
        let mut shared = None;
        for t in &wanted {
            if !self.is_open(*t) {
                let opened = self.read_in(map, raw, *t, &mut shared)?;
                self.opened.push(opened);
            }
        }
        self.rev += 1;
        Ok(wanted)
    }

    /// Read structure `tag` with no session, as [`Self::open_structure`]
    /// does, for [`Self::open_structure_read`] to open later.
    pub fn read_structure<R: Read + Seek>(
        map: &mut Map<R>,
        raw: &mut dyn RawSource,
        tag: TagId,
        instances: bool,
    ) -> Result<Vec<TargetRead>, Error> {
        let mut reader = StructureReader::new(map, tag, instances)?;
        let all = reader.read(map, raw, usize::MAX)?;
        reader.take(all);
        Ok(reader.finish())
    }

    /// [`Self::open_structure`] from a read made before.
    pub fn open_structure_read(&mut self, reads: Vec<TargetRead>) -> Vec<Target> {
        let wanted = reads.iter().map(TargetRead::target).collect();
        for read in reads {
            self.take_read(read);
        }
        self.rev += 1;
        wanted
    }

    /// The targets a whole structure opens: its clusters and, with
    /// `instances`, its definitions that have a raw block, in file order.
    fn structure_targets<R: Read + Seek>(map: &mut Map<R>, tag: TagId, instances: bool) -> Result<Vec<Target>, Error> {
        let render = StructureRender::read(map, tag)?;
        let mut wanted: Vec<Target> = render
            .clusters
            .iter()
            .enumerate()
            .filter(|(_, c)| c.geometry.block.block.is_some())
            .map(|(i, _)| Target::new(TargetKind::Cluster, tag, i as u32))
            .collect();
        if instances {
            wanted.extend(
                render
                    .instance_definitions
                    .iter()
                    .enumerate()
                    .filter(|(_, d)| d.geometry.block.block.is_some())
                    .map(|(i, _)| Target::new(TargetKind::InstanceDef, tag, i as u32)),
            );
        }
        Ok(wanted)
    }

    /// Close every unedited target of structure `tag`; edited ones stay
    /// (their edits still save).
    pub fn close_structure(&mut self, tag: TagId) {
        let targets: Vec<Target> = self.opened.iter().map(|o| o.target).filter(|t| t.tag == tag).collect();
        for t in targets {
            self.close(t);
        }
        self.rev += 1;
    }

    /// Why an edit of a target whose block is in another cache can't be
    /// written: that cache never is, and only a model's section gets a block
    /// of this map's own, where the map takes one.
    fn away_refusal(&self, o: &Opened) -> Option<String> {
        if self.is_local(o.target) {
            return None;
        }
        match (&o.source, &o.no_append) {
            (Source::Model { .. }, None) => None,
            (Source::Model { .. }, Some(why)) => Some(format!(
                "its raw block is in a shared cache, which the editor never writes, and this map cannot take a copy of its own: {why}"
            )),
            _ => Some("its raw block is in a shared cache, which the editor never writes".to_owned()),
        }
    }

    fn is_local(&self, t: Target) -> bool {
        match self.find(t).map(|o| &o.source) {
            Some(Source::Structure { section, .. }) => section.block.file == ResourceFile::Local,
            Some(Source::Model { local, .. }) => *local,
            Some(Source::Coll { .. }) => true,
            None => false,
        }
    }

    /// Leave edit mode on a target. An edited target stays open (its edits
    /// still save); an unedited one is dropped.
    pub fn close(&mut self, t: Target) -> bool {
        if self.active == Some(t) {
            self.active = None;
        }
        if self.edited(t) {
            return self.is_open(t);
        }
        let before = self.opened.len();
        self.opened.retain(|o| o.target != t);
        self.opened.len() != before
    }

    fn edited(&self, t: Target) -> bool {
        self.state.get(t).is_some() || self.state.lower_lods.contains(&t)
    }

    /// **Use for lower LODs**: point every lower level of detail of each
    /// permutation that draws model section `t` at `t` (`on`), or leave
    /// them as they were (`!on`). One undo step; saved as fixed patches of
    /// the permutations' LOD indices (docs/tools/mesh-edit/modeling-targets.md,
    /// "Render models"). Returns whether anything changed.
    pub fn set_use_for_lower_lods(&mut self, t: Target, on: bool) -> Result<bool, Error> {
        if t.kind != TargetKind::ModeSection {
            return Err(Error::Refused {
                target: t.id(),
                reason: "only a model section has levels of detail".into(),
            });
        }
        if !self.is_open(t) {
            return Err(Error::NotOpen(t.id()));
        }
        if self.state.lower_lods.contains(&t) == on {
            return Ok(false);
        }
        let before = self.state.clone();
        self.record(before, None, "use for lower LODs");
        if on {
            self.state.lower_lods.push(t);
        } else {
            self.state.lower_lods.retain(|&x| x != t);
        }
        self.rev += 1;
        Ok(true)
    }

    /// Whether model section `t` is used for its permutations' lower LODs.
    pub fn uses_for_lower_lods(&self, t: Target) -> bool {
        self.state.lower_lods.contains(&t)
    }

    fn read<R: Read + Seek>(
        &self,
        map: &mut Map<R>,
        raw: &mut dyn RawSource,
        target: Target,
    ) -> Result<Opened, Error> {
        self.read_in(map, raw, target, &mut None)
    }

    /// [`Self::read`] with what a structure's sections share (its render
    /// data, tag bytes, level and bucket sets) read once, into `shared`.
    fn read_in<R: Read + Seek>(
        &self,
        map: &mut Map<R>,
        raw: &mut dyn RawSource,
        target: Target,
        shared: &mut Option<Arc<StructShared>>,
    ) -> Result<Opened, Error> {
        let missing = || Error::NoTarget(target.id());
        let tag = map.tag(target.tag).map_err(|_| missing())?.clone();
        let name = tag
            .name
            .clone()
            .unwrap_or_else(|| format!("{:08x}", tag.id.0));
        let location = tag.location.ok_or_else(missing)?;
        let i = target.index as usize;
        match target.kind {
            TargetKind::Cluster | TargetKind::InstanceDef => {
                if shared.is_none() {
                    let render = StructureRender::read(map, target.tag)?;
                    // A wide twin's sections are its `wgeo` tag's (docs/engine/wide-geometry.md).
                    let sections = StructureSections::read(map, raw, target.tag).map_err(|e| Error::Refused {
                        target: target.id(),
                        reason: e.to_string(),
                    })?;
                    let bytes = map.read_tag_bytes(target.tag)?;
                    let lit = lit_sets(map, target.tag, &render);
                    let level = level_rebuild::read(map, target.tag).map(Arc::new).map_err(|e| e.to_string());
                    *shared = Some(Arc::new(StructShared { render, sections, bytes, lit, level }));
                }
                let StructShared { render, sections, bytes, lit, level: shared_level } = shared.as_deref().expect("read above");
                let header = match target.kind {
                    TargetKind::Cluster => render.clusters.get(i).map(|c| &c.geometry),
                    _ => render.instance_definitions.get(i).map(|d| &d.geometry),
                }
                .ok_or_else(missing)?;
                let materials = Some(render.material_count as usize);
                let section = match target.kind {
                    TargetKind::Cluster => sections.cluster(i, header, raw, materials)?,
                    _ => sections.definition(i, header, raw, materials)?,
                }
                .ok_or_else(missing)?;
                // A twin's section is viewed, never written: its `sbsp` block is a part table.
                let wide = sections.wide().is_some().then(|| level_geo::store::WIDE_WRITE_REFUSAL.to_owned());
                let source = section_source(&section, None)?;
                let src = SectionSource::new(
                    &section,
                    &header.block,
                    STRUCTURE_SECTION,
                    source.positions.clone(),
                    true,
                )
                .ok_or_else(missing)?;
                let head = TagView::new(bytes, location.address).at(0, 0x140)?.to_vec();
                let (block_at, stride) = match target.kind {
                    TargetKind::Cluster => (0xa0, tags::structure::Cluster::SIZE),
                    _ => (
                        tags::structure::SBSP_INSTANCE_DEFINITIONS + 4,
                        InstancedGeometryDefinition::SIZE,
                    ),
                };
                let address = u32_at(&head, block_at) + (i * stride) as u32;
                let record = record_at(map, location.space, address, stride, STRUCTURE_BLOCK_INFO)?;
                let bounds = (target.kind == TargetKind::Cluster).then(|| {
                    let at = field_at(map, location.space, address + 0x54);
                    (render.clusters[i].bounds, at)
                });
                let bucket_lit = lit_of(lit, target);
                let instances = if target.kind == TargetKind::InstanceDef {
                    render
                        .instances
                        .iter()
                        .enumerate()
                        .filter(|(_, p)| p.definition as usize == i)
                        .map(|(k, p)| (k as u32, p.clone()))
                        .collect()
                } else {
                    Vec::new()
                };
                let (mesh, _) = Mesh::from_triangles(source).map_err(Error::Mesh)?;
                let level = (target.kind == TargetKind::Cluster).then(|| shared_level.clone());
                Ok(Opened {
                    target,
                    name,
                    source: Source::Structure {
                        section: src,
                        material_count: render.material_count as usize,
                        bounds,
                        instances,
                        record,
                        bucket_lit,
                        wide,
                        level,
                    },
                    original: Arc::new(mesh),
                    no_append: map.raw_append_refusal().map(str::to_owned),
                })
            }
            TargetKind::Coll => {
                let source = Arc::new(CollSource::read(map, target.tag)?);
                let mesh = source.mesh(i)?;
                Ok(Opened {
                    target,
                    name,
                    source: Source::Coll { source, index: i },
                    original: Arc::new(mesh),
                    no_append: map.raw_append_refusal().map(str::to_owned),
                })
            }
            TargetKind::ModeSection => {
                let geometry = RenderModelGeometry::read(map, target.tag, raw)?;
                let model = match self.model(target.tag) {
                    Some(m) => m,
                    None => Arc::new(model_source(map, &geometry, location.space)?),
                };
                let s = geometry.sections.get(i).ok_or_else(missing)?;
                let source = section_source(&s.geometry, model.compression.as_ref())?;
                let (mesh, _) = Mesh::from_triangles(source).map_err(Error::Mesh)?;
                Ok(Opened {
                    target,
                    name,
                    source: Source::Model {
                        local: s.raw.file == ResourceFile::Local,
                        model,
                        section: i,
                    },
                    original: Arc::new(mesh),
                    no_append: map.raw_append_refusal().map(str::to_owned),
                })
            }
        }
    }

    /// A model already read for another of its open sections.
    fn model(&self, tag: TagId) -> Option<Arc<ModelSource>> {
        self.opened.iter().find_map(|o| match &o.source {
            Source::Model { model, .. } if model.tag == tag => Some(model.clone()),
            _ => None,
        })
    }

    /// The current mesh of an open target.
    pub fn mesh(&self, t: Target) -> Option<&Arc<Mesh>> {
        match self.state.get(t) {
            Some((_, m, _)) => Some(m),
            None => self.find(t).map(|o| &o.original),
        }
    }

    /// The mesh of an open target as it was opened.
    pub fn original(&self, t: Target) -> Option<&Arc<Mesh>> {
        self.find(t).map(|o| &o.original)
    }

    /// The op log: every `MeshOp` applied since the target was opened.
    /// Replaying it on the imported mesh gives the current one.
    pub fn ops(&self, t: Target) -> &[MeshOp] {
        self.state.get(t).map_or(&[], |e| e.2.as_slice())
    }

    /// An open structure definition's placements (index, placement).
    pub fn instances(&self, t: Target) -> &[(u32, InstancedGeometryInstance)] {
        match self.find(t).map(|o| &o.source) {
            Some(Source::Structure { instances, .. }) => instances,
            _ => &[],
        }
    }

    /// Replace an open collision BSP with polygons from an open render
    /// section's current mesh. The caller chooses sections in the same space.
    /// An empty material map assigns every triangle to collision material 0.
    pub fn collision_from_render(
        &mut self,
        render: Target,
        target: Target,
        materials: &[u16],
    ) -> Result<OpResult, Error> {
        let refused = |reason| Error::Refused {
            target: target.id(),
            reason,
        };
        if render.kind == TargetKind::Coll || target.kind != TargetKind::Coll {
            return Err(refused(
                "From render needs a render section and a collision BSP".into(),
            ));
        }
        if !self.is_open(target) {
            return Err(Error::NotOpen(target.id()));
        }
        let mesh = self.mesh(render).ok_or_else(|| Error::NotOpen(render.id()))?;
        let export = mesh.export();
        let mapped = if materials.is_empty() {
            Vec::new()
        } else {
            export
                .materials
                .iter()
                .map(|&m| {
                    materials.get(usize::from(m)).copied().ok_or_else(|| {
                        refused(format!("render material {m} has no collision material mapping"))
                    })
                })
                .collect::<Result<Vec<_>, _>>()?
        };
        let polygons = from_render(
            &export.positions,
            &export.triangles,
            &mapped,
            &FromRender::default(),
        );
        if polygons.is_empty() {
            return Err(refused("the render section has no usable triangles".into()));
        }
        let faces = polygons
            .into_iter()
            .map(|p| PolygonFace {
                points: p.points,
                material: p.material,
                group: coll::group_of(p.flags, p.breakable_surface),
            })
            .collect();
        self.apply(target, &[MeshOp::ReplacePolygons { faces }], None)
    }

    /// The polygons of each open collision BSP of `made` replaced, as ONE
    /// undo step: all of them or, when one does not compile, none. The
    /// refusal names the BSP.
    pub fn replace_collision(&mut self, made: Vec<(Target, Vec<PolygonFace>)>) -> Result<(), Error> {
        let mut staged = Vec::with_capacity(made.len());
        for (t, faces) in made {
            let Some(Source::Coll { source, index }) = self.find(t).map(|o| &o.source) else {
                return Err(Error::NotOpen(t.id()));
            };
            let ops = vec![MeshOp::ReplacePolygons { faces }];
            let (mesh, _) = self.stage(t, &ops)?;
            source
                .writes(*index, &coll::polygons_from_mesh(&mesh))
                .map_err(|reason| Error::Refused { target: t.id(), reason })?;
            staged.push((t, ops, mesh));
        }
        if staged.is_empty() {
            return Ok(());
        }
        let before = self.state.clone();
        self.record(before, None, "replace the collision");
        for (t, ops, mesh) in staged {
            self.put_mesh(t, &ops, mesh);
        }
        self.rev += 1;
        Ok(())
    }

    /// `ops` run on a copy of an open target's mesh: the result and what
    /// the last op did, with the refusals that hold before any write.
    fn stage(&self, t: Target, ops: &[MeshOp]) -> Result<(Mesh, OpResult), Error> {
        if ops.iter().any(|op| matches!(op, MeshOp::UvProject { .. } | MeshOp::UvPlace { .. } | MeshOp::UvSeam { .. } | MeshOp::UvTransform { .. } | MeshOp::UvPin { .. } | MeshOp::UvPinCorners { .. } | MeshOp::UvSelectIsland | MeshOp::UvUnwrap { .. })) {
            let opened = self.find(t).ok_or_else(|| Error::NotOpen(t.id()))?;
            let section = match &opened.source {
                Source::Structure { section, .. } => Some(section),
                Source::Model { model, section, .. } => model.sections[*section].as_ref(),
                Source::Coll { .. } => None,
            };
            if !section.is_some_and(SectionSource::has_uvs) {
                return Err(Error::Refused { target: t.id(), reason: "the section has no editable texture coordinate stream".into() });
            }
        }
        let mut mesh = Mesh::clone(self.mesh(t).ok_or_else(|| Error::NotOpen(t.id()))?);
        let weighs = ops.iter().any(MeshOp::writes_weights);
        if weighs {
            self.section_bones(t)?;
        }
        let mut last = OpResult::default();
        for (i, op) in ops.iter().enumerate() {
            last = mesh.apply(op).map_err(|e| {
                if ops.len() == 1 {
                    Error::Mesh(e)
                } else {
                    Error::Op(i, e)
                }
            })?;
        }
        if weighs {
            self.check_bones(t, &mesh)?;
        }
        if ops.is_empty() {
            let (verts, edges, faces) = mesh.counts();
            last = OpResult {
                verts,
                edges,
                faces,
                selected: mesh.selection().len(),
                ..OpResult::default()
            };
        }
        if ops.iter().any(|op| matches!(op, MeshOp::ReplacePolygons { .. })) {
            let opened = self.find(t).expect("open target");
            let Source::Coll { source, index } = &opened.source else {
                return Err(Error::Refused {
                    target: t.id(),
                    reason: "polygon replacement requires a collision BSP".into(),
                });
            };
            source
                .writes(*index, &coll::polygons_from_mesh(&mesh))
                .map_err(|reason| Error::Refused {
                    target: t.id(),
                    reason,
                })?;
        }
        if let Some(reason) = self.bucket_refusal(t, &mesh) {
            return Err(Error::Refused { target: t.id(), reason });
        }
        Ok((mesh, last))
    }

    /// Why `mesh` cannot stand as `t`'s edit at edit time: its section is
    /// lit by lightmap buckets (by vertex order) and `mesh` exports other
    /// vertices or triangles than the untouched mesh does. A selection or a
    /// move exports the same counts, so only a topology change is refused.
    fn bucket_refusal(&self, t: Target, mesh: &Mesh) -> Option<String> {
        let o = self.find(t)?;
        let Source::Structure { bucket_lit: Some(why), .. } = &o.source else {
            return None;
        };
        let (now, base) = (mesh.export(), o.original.export());
        let same = now.positions.len() == base.positions.len()
            && now.triangles == base.triangles
            && now.materials == base.materials;
        (!same).then(|| why.clone())
    }

    /// Apply `ops` to an open target as one undo step: all of them or,
    /// when one fails, none. With `merge`, a run of calls with the same
    /// key is one step (a gizmo drag), until [`Self::seal`].
    pub fn apply(
        &mut self,
        t: Target,
        ops: &[MeshOp],
        merge: Option<u64>,
    ) -> Result<OpResult, Error> {
        let (mesh, last) = self.stage(t, ops)?;
        let sculpted = ops.iter().any(|op| matches!(op, MeshOp::Sculpt(_)));
        let surface = ops.iter().any(bsp_step::changes_surface);
        // A structure in step rebuilds its level on every surface edit; a
        // drag's merged steps rebuild it once, when the run is sealed.
        let follow = self.follows(t, ops).map_err(|reason| Error::Refused { target: t.id(), reason })?;
        let defer = follow && !sculpted && merge.is_some();
        let level = if defer || !(surface || sculpted || follow) {
            None
        } else {
            self.stroke_collision(t, &mesh, sculpted || follow).map_err(|reason| Error::Refused {
                target: t.id(),
                reason,
            })?
        };
        let before = self.state.clone();
        self.record(before, merge, did(ops.iter()));
        self.put_mesh(t, ops, mesh);
        if let Some(change) = level {
            self.put_level(t.tag, change);
        }
        if defer {
            self.pending_level = Some(t);
        }
        self.rev += 1;
        Ok(last)
    }

    /// Keep `mesh` as `t`'s current one, `ops` added to its log.
    fn put_mesh(&mut self, t: Target, ops: &[MeshOp], mesh: Mesh) {
        let mut log = self.ops(t).to_vec();
        log.extend_from_slice(ops);
        let entry = (t, Arc::new(mesh), Arc::new(log));
        match self.state.edits.iter_mut().find(|e| e.0 == t) {
            Some(e) => *e = entry,
            None => self.state.edits.push(entry),
        }
    }

    /// Apply each step's ops to its target as ONE undo step (a whole
    /// BSP's edit reaches many clusters): every step or, when one is
    /// refused, none. A structure in step has its level rebuilt once
    /// over all of the changed clusters, not once per cluster; with
    /// `merge`, a run of calls with one key is one step and the rebuild
    /// waits for [`Self::seal`]. Sculpt strokes are one cluster's
    /// ([`Self::apply`]) and refused here.
    pub fn apply_many(
        &mut self,
        steps: &[(Target, Vec<MeshOp>)],
        merge: Option<u64>,
    ) -> Result<Vec<(Target, OpResult)>, Error> {
        if steps.iter().any(|(_, ops)| ops.iter().any(|op| matches!(op, MeshOp::Sculpt(_) | MeshOp::ReplacePolygons { .. }))) {
            let (t, _) = &steps[0];
            return Err(Error::Refused { target: t.id(), reason: "a sculpt stroke or a polygon replacement is one target's: apply it alone".into() });
        }
        for (i, (t, _)) in steps.iter().enumerate() {
            if steps[..i].iter().any(|(u, _)| u == t) {
                return Err(Error::Refused { target: t.id(), reason: "a target is named twice in one step".into() });
            }
        }
        let mut staged = Vec::with_capacity(steps.len());
        for (t, ops) in steps {
            let (mesh, last) = self.stage(*t, ops)?;
            staged.push((*t, ops.as_slice(), mesh, last));
        }
        // The structures whose level these steps rebuild.
        let mut tags: Vec<(TagId, Target)> = Vec::new();
        for (t, ops, ..) in &staged {
            let follow = self.follows(*t, ops).map_err(|reason| Error::Refused { target: t.id(), reason })?;
            let surface = ops.iter().any(bsp_step::changes_surface);
            let levelled = self.state.levels.iter().any(|l| l.0 == t.tag);
            if (follow || (surface && levelled)) && t.kind == TargetKind::Cluster && !tags.iter().any(|x| x.0 == t.tag) {
                tags.push((t.tag, *t));
            }
        }
        let defer = merge.is_some();
        let mut levels = Vec::new();
        if !defer {
            let over: Vec<(Target, &Mesh)> = staged.iter().map(|(t, _, m, _)| (*t, m)).collect();
            for (tag, any) in &tags {
                let change = self
                    .level_over(*any, &over)
                    .map_err(|reason| Error::Refused { target: any.id(), reason })?;
                levels.push((*tag, change));
            }
        }
        let before = self.state.clone();
        self.record(before, merge, did(staged.iter().flat_map(|(_, ops, ..)| ops.iter())));
        let mut out = Vec::with_capacity(staged.len());
        for (t, ops, mesh, last) in staged {
            self.put_mesh(t, ops, mesh);
            out.push((t, last));
        }
        for (tag, change) in levels {
            self.put_level(tag, change);
        }
        // A merged step that rebuilds nothing (a selection in the middle
        // of a drag) keeps the drag's pending rebuild.
        if defer && let Some(&(_, any)) = tags.first() {
            self.pending_level = Some(any);
        }
        self.rev += 1;
        Ok(out)
    }

    /// Keep `change` as structure `tag`'s rebuilt level in the undo state.
    fn put_level(&mut self, tag: TagId, change: LevelChange) {
        let change = Arc::new(change);
        match self.state.levels.iter_mut().find(|l| l.0 == tag) {
            Some(l) => l.1 = change,
            None => self.state.levels.push((tag, change)),
        }
    }

    /// The collision a stroke rewrites with it (docs/tools/mesh-edit/modeling.md,
    /// "Sculpting"). A `coll` BSP compiles as its save compiles it
    /// (`CollSource::writes`: the limits and the tag's materials). A
    /// structure cluster's level collision, portals and pathfinding are
    /// rebuilt over every edited cluster of its structure
    /// ([`level_rebuild`]), on a stroke and on every later edit of a
    /// structure already sculpted; the result is kept in the undo state and
    /// written by the save. An instanced definition's own collision is not
    /// rebuilt, so a stroke on one is refused. A model section has no
    /// collision of its own. The error is why the edit is refused.
    fn stroke_collision(&self, t: Target, mesh: &Mesh, sculpted: bool) -> Result<Option<LevelChange>, String> {
        let opened = self.find(t).ok_or_else(|| format!("{t} is not open"))?;
        match &opened.source {
            Source::Coll { source, index } if sculpted => source
                .writes(*index, &coll::polygons_from_mesh(mesh))
                .map(|_| None)
                .map_err(|e| format!("the collision compiler refuses the stroke: {e}")),
            Source::Structure { level: None, .. } if sculpted => Err(
                "an instanced definition's own collision is not rebuilt: sculpt the cluster it stands in".into(),
            ),
            Source::Structure { level: Some(level), .. }
                if sculpted || self.state.levels.iter().any(|l| l.0 == t.tag) =>
            {
                let level = level
                    .as_ref()
                    .map_err(|e| format!("the structure's level collision cannot be read: {e}"))?;
                let sections = self.sections(t, mesh);
                level.rebuild(&sections).map(Some)
            }
            _ => Ok(None),
        }
    }

    /// Every edited cluster of `t`'s structure as a section edit, `t` with
    /// `mesh`.
    fn sections(&self, t: Target, mesh: &Mesh) -> Vec<SectionEdit> {
        self.sections_over(t.tag, &[(t, mesh)])
    }

    /// The structure `tag`'s clusters whose surface an edit changed, as
    /// section edits: the ones in `over` with those meshes, and any other
    /// open cluster whose log holds an op that changed its surface. A
    /// cluster only selected from (a whole BSP opens every cluster) costs
    /// nothing here.
    fn sections_over(&self, tag: TagId, over: &[(Target, &Mesh)]) -> Vec<SectionEdit> {
        let tris = |e: &Export, material: &dyn Fn(u16, u16) -> u16| -> Vec<Tri> {
            e.triangles
                .iter()
                .zip(e.groups.iter().copied().zip(e.materials.iter().copied()))
                .map(|(tri, (group, slot))| Tri { points: tri.map(|v| e.positions[v as usize]), material: material(group, slot) })
                .collect()
        };
        self.opened
            .iter()
            .filter(|o| o.target.tag == tag && o.target.kind == TargetKind::Cluster)
            .filter_map(|o| {
                let now: &Mesh = match over.iter().find(|(t, _)| *t == o.target) {
                    Some((_, m)) => m,
                    None => {
                        let e = self.state.get(o.target)?;
                        if !e.2.iter().any(bsp_step::changes_surface) {
                            return None;
                        }
                        &e.1
                    }
                };
                let before = o.original.export();
                let from_part: BTreeMap<_, _> = before.groups.iter().copied().zip(before.materials.iter().copied()).collect();
                let used: BTreeSet<_> = before.materials.iter().copied().collect();
                // A shader brought in from another room has no collision to
                // inherit here. Keep the face's source part as the collision
                // reference so repainting a pulled cap leaves it solid.
                let slot = |group, slot| if used.contains(&slot) { slot } else { from_part.get(&group).copied().unwrap_or(slot) };
                Some(SectionEdit {
                    cluster: o.target.index as i16,
                    before: tris(&before, &|_, slot| slot),
                    after: tris(&now.export(), &slot),
                })
            })
            .collect()
    }

    /// The level of the structure of cluster `any`, rebuilt over every
    /// changed cluster with the meshes in `over` as they will be.
    fn level_over(&self, any: Target, over: &[(Target, &Mesh)]) -> Result<LevelChange, String> {
        let opened = self.find(any).ok_or_else(|| format!("{any} is not open"))?;
        let Source::Structure { level: Some(level), .. } = &opened.source else {
            return Err("an instanced definition's own collision is not rebuilt: sculpt the cluster it stands in".into());
        };
        let level = level
            .as_ref()
            .map_err(|e| format!("the structure's level collision cannot be read: {e}"))?;
        level.rebuild(&self.sections_over(any.tag, over))
    }

    /// The rebuilt level of a sculpted structure, while the undo state has
    /// one.
    pub fn level_change(&self, structure: TagId) -> Option<&LevelChange> {
        self.state.levels.iter().find(|l| l.0 == structure).map(|l| &*l.1)
    }

    /// Added collision solids, saved and staged separately from mesh patches.
    pub fn collision_boxes(&self) -> &BTreeMap<TagId, Arc<LevelEdit>> {
        &self.state.boxes
    }

    /// Each successful addition or non-empty clear is one geometry step.
    pub fn set_collision_boxes(&mut self, tag: TagId, edit: Option<LevelEdit>) -> bool {
        if edit.is_none() && !self.state.boxes.contains_key(&tag) {
            return false;
        }
        self.seal();
        self.record(self.state.clone(), None, if edit.is_some() { "add collision boxes" } else { "remove the collision boxes" });
        if let Some(edit) = edit {
            self.state.boxes.insert(tag, Arc::new(edit));
        } else {
            self.state.boxes.remove(&tag);
        }
        self.rev += 1;
        true
    }

    /// Number the steps from here on `steps`, which the map's other
    /// documents number theirs on: whoever holds them can undo in one order.
    pub fn share_steps(&mut self, steps: Arc<AtomicU64>) {
        self.steps = steps;
    }

    /// The number of the step [`Self::undo`] takes.
    pub fn step_serial(&self) -> Option<u64> {
        self.undo.can_undo().then_some(self.state.step)
    }

    /// The number of the step [`Self::redo`] takes.
    pub fn redo_serial(&self) -> Option<u64> {
        self.undo.next_redo().map(|state| state.step)
    }

    /// `before` as an undo step, or with `merge` as part of the last one
    /// that had it. The change itself follows.
    fn record(&mut self, before: State, merge: Option<u64>, what: &'static str) {
        match merge {
            Some(key) => self.undo.record_coalesced(before, key),
            None => self.undo.record(before),
        }
        self.state.step = self.steps.fetch_add(1, Ordering::Relaxed) + 1;
        self.state.what = what;
    }

    /// The number of each step [`Self::undo`] (`undo`), or [`Self::redo`],
    /// takes, the next one first, and what it did.
    pub fn steps(&self, undo: bool) -> impl Iterator<Item = (u64, &'static str)> {
        self.undo.changes(&self.state, undo).map(|(_, after)| (after.step, after.what))
    }

    /// End a run of merged steps. A drag on a cluster in step has its
    /// level rebuilt now; one the rebuild refuses is taken back, and
    /// [`Self::take_refusal`] says why.
    pub fn seal(&mut self) {
        self.undo.break_coalescing();
        self.settle_level();
    }

    pub fn can_undo(&self) -> bool {
        self.undo.can_undo()
    }
    pub fn can_redo(&self) -> bool {
        self.undo.can_redo()
    }
    pub fn discard_redo(&mut self) {
        self.undo.discard_redo();
    }
    pub fn undo(&mut self) -> bool {
        self.pending_level = None;
        let done = self.undo.undo(&mut self.state);
        self.rev += u64::from(done);
        done
    }
    /// Undo the last step and forget it (nothing to redo): a cancelled
    /// drag, or a live drag's frame that the next one replaces.
    pub fn take_back(&mut self) -> bool {
        self.pending_level = None;
        let done = self.undo.take_back(&mut self.state);
        self.rev += u64::from(done);
        done
    }
    pub fn redo(&mut self) -> bool {
        self.pending_level = None;
        let done = self.undo.redo(&mut self.state);
        self.rev += u64::from(done);
        done
    }

    /// The write class of a target's edit, and why it cannot be written
    /// when it cannot.
    fn classify(&self, o: &Opened) -> Classified {
        let mesh = self.mesh(o.target).expect("open");
        let key = Arc::downgrade(mesh);
        let hit = |c: &Vec<(Target, Weak<Mesh>, Arc<Classified>)>| {
            c.iter()
                .find(|e| e.0 == o.target && Weak::ptr_eq(&e.1, &key))
                .map(|e| e.2.clone())
        };
        if let Some(done) = hit(&self.classified.lock().expect("classified")) {
            return Classified::clone(&done);
        }
        let done = Arc::new(self.classify_now(o));
        let mut cache = self.classified.lock().expect("classified");
        cache.retain(|e| e.1.strong_count() > 0 && e.0 != o.target);
        cache.push((o.target, key, done.clone()));
        Classified::clone(&done)
    }

    fn classify_now(&self, o: &Opened) -> Classified {
        self.classify_as(o, self.mesh(o.target).expect("open"))
    }

    /// [`Self::classify`] with `mesh` as the target's.
    fn classify_as(&self, o: &Opened, mesh: &Mesh) -> Classified {
        let export = mesh.export();
        if let Source::Coll { .. } = &o.source {
            // Compiled again whole, so any change to a polygon is a write.
            let changed = collision_build::coll::polygons_from_mesh(mesh)
                != collision_build::coll::polygons_from_mesh(&o.original);
            let class = if changed {
                WriteClass::GrownBlocks
            } else {
                WriteClass::Unchanged
            };
            return (class, None, export);
        }
        // Against what the untouched mesh exports, which need not equal the
        // raw source: an unedited mesh that a selection put in the undo state
        // is not a grown one.
        let base = o.original.export();
        if export.positions.len() != base.positions.len()
            || export.triangles != base.triangles
            || export.materials != base.materials
        {
            let refused = self.away_refusal(o).or_else(|| match &o.source {
                Source::Structure { bucket_lit, .. } => bucket_lit.clone(),
                Source::Model { .. } | Source::Coll { .. } => None,
            });
            let refused = refused.or_else(|| self.reskin(o.target, &export).err());
            return (WriteClass::Grown, refused, export);
        }
        let reskin = self.reskin(o.target, &export);
        if !matches!(reskin, Ok(None)) {
            return (WriteClass::Grown, self.away_refusal(o).or_else(|| reskin.err()), export);
        }
        let changed = export.corners.iter().any(|c| c.dirty != 0);
        let class = if changed {
            WriteClass::InPlace
        } else {
            WriteClass::Unchanged
        };
        (class, self.away_refusal(o).filter(|_| changed), export)
    }

    /// `geometry.check` for every open target, or one.
    pub fn check(&self, only: Option<Target>) -> Vec<Check> {
        let mut out = Vec::new();
        for o in &self.opened {
            if only.is_some_and(|t| t != o.target) {
                continue;
            }
            let mesh = self.mesh(o.target).expect("open");
            let (class, mut refused, export) = self.classify(o);
            let coll = matches!(o.source, Source::Coll { .. });
            let changed = |what: u8| if coll { 0 } else { export.corners.iter().filter(|c| c.dirty & what != 0).count() };
            if self.is_apart(o.target) {
                refused = None;
            } else if refused.is_none() && class != WriteClass::Unchanged {
                refused = match &o.source {
                    Source::Structure { .. } => self.target_patches(o, &export, class).err(),
                    Source::Model { model, .. } => self
                        .model_patches(model, &self.edited_sections(model), &mut Patches::default())
                        .err()
                        .map(|e| e.to_string()),
                    Source::Coll { source, index } => source
                        .writes(*index, &collision_build::coll::polygons_from_mesh(mesh))
                        .err(),
                };
            }
            out.push(Check {
                target: o.target,
                class,
                verts: mesh.vert_count(),
                faces: mesh.face_count(),
                lightmap_stale: mesh
                    .face_ids()
                    .filter(|&f| mesh.face_flags(f) & face_flags::LIGHTMAP_STALE != 0)
                    .count(),
                moved: changed(dirty::POSITION),
                weighed: changed(dirty::SKIN),
                refused,
                ops: self.ops(o.target).len(),
            });
        }
        out
    }

    /// Whether any open target has an edit a save would write or refuse.
    pub fn has_changes(&self) -> bool {
        self.opened.iter().filter(|o| !self.is_apart(o.target)).any(|o| {
            (self.state.get(o.target).is_some() && self.classify(o).0 != WriteClass::Unchanged)
                || self.state.lower_lods.contains(&o.target)
        }) || self.placed_pieces() > 0
    }

    /// The patches of one structure target (a model section's are the
    /// model's, in [`Self::model_patches`]).
    fn target_patches(
        &self,
        o: &Opened,
        export: &Export,
        class: WriteClass,
    ) -> Result<Patches, String> {
        let mut p = Patches::default();
        match &o.source {
            Source::Structure {
                section,
                material_count,
                bounds,
                record,
                wide,
                ..
            } => {
                if let Some(why) = wide {
                    return Err(why.clone());
                }
                if class == WriteClass::Grown {
                    let past = |count: usize| export.materials.iter().copied().find(|&m| m != u16::MAX && usize::from(m) >= count);
                    let count = material_count + self.added_materials(o.target.tag).len();
                    if let Some(material) = past(count) {
                        return Err(format!("material {material} is outside the structure's {count} materials"));
                    }
                    let relists = past(*material_count).is_some();
                    let g = grow::grow(
                        section,
                        export,
                        &grow::Options {
                            compression: None,
                            was: None,
                            sky: false,
                            visibility: true,
                            skin: None,
                            brought: &[],
                        },
                    )?;
                    grown_writes(
                        o.target,
                        o.no_append.as_deref(),
                        section,
                        record,
                        &g,
                        &Owner::Structure { relists },
                        &mut p,
                    )?;
                } else {
                    let data = rewrite(
                        section,
                        &export.positions,
                        Some(&export.corners),
                        None,
                        None,
                    )?;
                    raw_writes(o.target, section, block_runs(section, &data)?, &mut p.raw);
                }
                if let Some((old, at)) = bounds {
                    let mut new = *old;
                    for (i, c) in export.corners.iter().enumerate() {
                        if c.dirty & dirty::POSITION == 0 {
                            continue;
                        }
                        let q = export.positions[i];
                        for k in 0..3 {
                            new[2 * k] = new[2 * k].min(q[k]);
                            new[2 * k + 1] = new[2 * k + 1].max(q[k]);
                        }
                    }
                    // Bounds that only hold with a new block go with it.
                    match p.appended.last_mut() {
                        Some(a) => field_writes(*at, old, &new, &mut a.writes),
                        None => field_writes(*at, old, &new, &mut p.tags),
                    }
                }
            }
            Source::Model { .. } => {
                return Err("a model section is written with its model".into());
            }
            Source::Coll { .. } => {
                return Err("a collision BSP is compiled whole, not patched".into());
            }
        }
        Ok(p)
    }

    /// The edited sections of a model, with their exports and classes.
    fn edited_sections(&self, model: &Arc<ModelSource>) -> Vec<(usize, Export, WriteClass)> {
        self.opened
            .iter()
            .filter(|o| self.state.get(o.target).is_some())
            .filter_map(|o| match &o.source {
                Source::Model {
                    model: m, section, ..
                } if Arc::ptr_eq(m, model) => {
                    let (class, _, export) = self.classify(o);
                    (class != WriteClass::Unchanged).then_some((*section, export, class))
                }
                _ => None,
            })
            .collect()
    }

    /// One model's patches: each edited section in place or grown. The
    /// compression box grows to hold the edited sections' vertices and
    /// their places on the pictures, and
    /// then every section of the model is quantised into it (each at its
    /// own size, or grown). A section in another cache is copied into this
    /// map as it is written ([`own_writes`]).
    fn model_patches(
        &self,
        model: &Arc<ModelSource>,
        edited: &[(usize, Export, WriteClass)],
        out: &mut Patches,
    ) -> Result<(), Error> {
        let target = |s: usize| Target::new(TargetKind::ModeSection, model.tag, s as u32);
        let refuse = |s: usize, reason: String| Error::Refused {
            target: target(s).id(),
            reason,
        };
        let no_append = self.opened.iter().find_map(|o| match &o.source {
            Source::Model { model: m, .. } if Arc::ptr_eq(m, model) => Some(o.no_append.clone()),
            _ => None,
        });
        let no_append = no_append.flatten();
        let old = model.compression.unwrap_or_default();
        let mut grown = old.position;
        let mut laid = old.texcoord;
        for (s, e, _) in edited {
            let boxed = model.compression.is_some()
                && model.sections.get(*s).and_then(Option::as_ref).is_some_and(|src| src.streams.iter().any(|t| t.kind == VertexKind::CompressedTexcoord));
            for c in e.corners.iter().filter(|c| boxed && c.dirty & dirty::UV != 0) {
                for k in 0..2 {
                    // A place that rounds into the box leaves it alone.
                    if quantize(c.uv[k], old.texcoord[2 * k], old.texcoord[2 * k + 1]).is_none() {
                        laid[2 * k] = laid[2 * k].min(c.uv[k]);
                        laid[2 * k + 1] = laid[2 * k + 1].max(c.uv[k]);
                    }
                }
            }
            for (i, c) in e.corners.iter().enumerate() {
                if c.dirty & dirty::POSITION == 0 {
                    continue;
                }
                for k in 0..3 {
                    grown[2 * k] = grown[2 * k].min(e.positions[i][k]);
                    grown[2 * k + 1] = grown[2 * k + 1].max(e.positions[i][k]);
                }
            }
        }
        let regrown = grown != old.position || laid != old.texcoord;
        if regrown && model.box_at.is_none() {
            return Err(refuse(
                edited[0].0,
                "the model has no compression box to grow".into(),
            ));
        }
        let boxed = Compression {
            position: grown,
            texcoord: laid,
        };
        let was = regrown.then_some(&old);
        let compression = if regrown {
            Some(&boxed)
        } else {
            model.compression.as_ref()
        };
        for (s, src) in model.sections.iter().enumerate() {
            let edit = edited.iter().find(|(k, ..)| *k == s);
            if edit.is_none() && !regrown {
                continue;
            }
            let src = src.as_ref().ok_or_else(|| {
                let why = if edit.is_some() {
                    "it has no raw block"
                } else {
                    "growing the model's compression box rewrites every section, and this one has no raw block"
                };
                refuse(s, why.into())
            })?;
            let mut same_size = |data: &SectionData, corners: &[mesh_edit::Corner]| -> Result<(), String> {
                if src.is_away() {
                    let record = model.records[s].as_ref().ok_or("its section record was not read")?;
                    return own_writes(target(s), no_append.as_deref(), src, record, data, out);
                }
                out.from_disc |= rewrites_untouched(src, data, corners);
                raw_writes(target(s), src, block_runs(src, data)?, &mut out.raw);
                Ok(())
            };
            match edit {
                Some((_, e, WriteClass::Grown)) => {
                    let record = model.records[s]
                        .as_ref()
                        .ok_or_else(|| refuse(s, "its section record was not read".into()))?;
                    let skin = self.reskin(target(s), e).map_err(|r| refuse(s, r))?;
                    let g = grow::grow(
                        src,
                        e,
                        &grow::Options {
                            compression,
                            was,
                            sky: model.sky,
                            visibility: false,
                            skin: skin.as_ref(),
                            brought: self.brought_parts(target(s)),
                        },
                    )
                    .map_err(|r| refuse(s, r))?;
                    out.from_disc |= rewrites_untouched(src, &g.data, &e.corners);
                    let owner = Owner::Model(skin.as_ref());
                    grown_writes(target(s), no_append.as_deref(), src, record, &g, &owner, out)
                        .map_err(|r| refuse(s, r))?;
                }
                Some((_, e, _)) => {
                    let mut data = rewrite(src, &e.positions, Some(&e.corners), compression, was)
                        .map_err(|r| refuse(s, r))?;
                    skin::rewrite(src, &mut data, e).map_err(|r| refuse(s, r))?;
                    same_size(&data, &e.corners).map_err(|r| refuse(s, r))?;
                }
                None => {
                    let data = rewrite(src, &src.positions, None, compression, was)
                        .map_err(|r| refuse(s, r))?;
                    same_size(&data, &[]).map_err(|r| refuse(s, r))?;
                }
            }
        }
        if regrown && let Some(at) = model.box_at {
            field_writes(at, &old.position, &grown, &mut out.tags);
            field_writes(FieldAt { address: at.address + BOX_TEXCOORD, ..at }, &old.texcoord, &laid, &mut out.tags);
        }
        Ok(())
    }

    /// The LOD index patches of the model sections used for lower LODs:
    /// in each permutation that draws section `s` at level `k`, every
    /// present level below `k` is pointed at `s`.
    fn lod_patches(&self, out: &mut Patches) {
        for &t in self.state.lower_lods.iter().filter(|t| !self.is_apart(**t)) {
            let Some(Source::Model { model, section, .. }) = self.find(t).map(|o| &o.source)
            else {
                continue;
            };
            let s = *section as i16;
            for (at, lods) in &model.lods {
                let Some(k) = lods.iter().rposition(|&x| x == s) else {
                    continue;
                };
                let mut new = *lods;
                for slot in new.iter_mut().take(k) {
                    if *slot != -1 {
                        *slot = s;
                    }
                }
                let bytes = |l: &[i16; 6]| -> Vec<u8> { l.iter().flat_map(|v| v.to_le_bytes()).collect() };
                let field = FieldAt {
                    space: at.space,
                    address: at.address + 4,
                };
                diff_writes(field, &bytes(lods), &bytes(&new), &mut out.tags);
            }
        }
    }

    /// What a save writes: every open target's patches, in place or
    /// grown. A model's compression box grows to hold its edited sections'
    /// vertices and their places on the pictures, and then every section of
    /// the model is quantised into
    /// it ([`Self::model_patches`]); a section used for lower LODs points
    /// its permutations' lower levels at itself. Refused whole, naming the
    /// target, when an edit cannot be written.
    pub fn changes(&self) -> Result<Patches, Error> {
        self.no_pieces()?;
        self.collect(false, &[])
    }

    /// [`Self::changes`] as a running game takes them: without the
    /// collision [`Self::live_collision`] swaps (a `coll` BSP's blocks and
    /// physics slot, a sculpted structure's level collision) and without
    /// a sculpted structure's pathfinding, which the game keeps as it holds
    /// it. A sculpted structure's portals stay: they name planes of the
    /// rebuilt BSP.
    pub fn changes_live(&self) -> Result<Patches, Error> {
        self.no_pieces()?;
        self.collect(true, &[])
    }

    /// Refused while a placed piece is no part of its room.
    fn no_pieces(&self) -> Result<(), Error> {
        match self.state.snipped.iter().find(|s| !s.placements.is_empty()) {
            Some(s) => Err(Error::Refused { target: s.from.id(), reason: surgery::SNIPPED_SAVE_REFUSAL.into() }),
            None => Ok(()),
        }
    }

    /// The collision a running game swaps for the edits
    /// (docs/tools/mesh-edit/modeling.md, "In a running game"): each edited `coll`
    /// BSP compiled again, and each sculpted structure's rebuilt level.
    /// Refused, naming the target, when a `coll` BSP does not compile.
    pub fn live_collision(&self) -> Result<Vec<LiveCollision>, Error> {
        let mut out = Vec::new();
        for o in &self.opened {
            let Source::Coll { source, index } = &o.source else {
                continue;
            };
            if self.state.get(o.target).is_none() {
                continue;
            }
            let polygons = coll::polygons_from_mesh(self.mesh(o.target).expect("open"));
            if polygons == coll::polygons_from_mesh(&o.original) {
                continue;
            }
            let live = source.live(*index, &polygons).map_err(|reason| Error::Refused {
                target: o.target.id(),
                reason,
            })?;
            out.push(live);
        }
        for (tag, change) in &self.state.levels {
            if let Some(level) = self.structure_level(*tag) {
                out.push(LiveCollision::structure(
                    &level.level,
                    &change.rebuilt.level,
                    level.pathfinding.is_some(),
                ));
            }
        }
        Ok(out)
    }

    /// A structure's level, portals and pathfinding as read, from any of
    /// its open clusters.
    fn structure_level(&self, tag: TagId) -> Option<&StructureLevel> {
        self.opened.iter().find_map(|o| match &o.source {
            Source::Structure { level: Some(Ok(level)), .. } if o.target.tag == tag => Some(&**level),
            _ => None,
        })
    }

    /// The patches of every edit, with `rooms` in place of those clusters'
    /// meshes.
    fn collect(&self, live: bool, rooms: &[(Target, Mesh)]) -> Result<Patches, Error> {
        let mut out = Patches::default();
        let refuse = |t: Target, reason: String| Error::Refused {
            target: t.id(),
            reason,
        };
        let mut models: Vec<Arc<ModelSource>> = Vec::new();
        for o in &self.opened {
            let room = rooms.iter().find(|(t, _)| *t == o.target).map(|(_, mesh)| mesh);
            if (room.is_none() && self.state.get(o.target).is_none()) || self.is_apart(o.target) {
                continue;
            }
            let (class, refused, export) = match room {
                Some(mesh) => self.classify_as(o, mesh),
                None => self.classify(o),
            };
            if let Some(r) = refused {
                return Err(refuse(o.target, r));
            }
            if class == WriteClass::Unchanged {
                continue;
            }
            match &o.source {
                Source::Structure { .. } => {
                    let p = self
                        .target_patches(o, &export, class)
                        .map_err(|r| refuse(o.target, r))?;
                    out.tags.extend(p.tags);
                    out.raw.extend(p.raw);
                    out.appended.extend(p.appended);
                }
                Source::Coll { .. } if live => {}
                Source::Coll { source, index } => {
                    let mesh = self.mesh(o.target).expect("open");
                    let w = source
                        .writes(*index, &collision_build::coll::polygons_from_mesh(mesh))
                        .map_err(|r| refuse(o.target, r))?;
                    out.from_disc = true;
                    out.tags.extend(w.patches);
                    out.push_grown(o.target.tag, w.grown);
                }
                Source::Model { model, .. } => {
                    if !models.iter().any(|m| Arc::ptr_eq(m, model)) {
                        models.push(model.clone());
                    }
                }
            }
        }
        for model in &models {
            self.model_patches(model, &self.edited_sections(model), &mut out)?;
        }
        self.lod_patches(&mut out);
        for (tag, change) in &self.state.levels {
            let Some(level) = self.structure_level(*tag) else { continue };
            out.from_disc |= !live;
            let w = if live { level.portal_writes(change) } else { level.writes(change) };
            out.tags.extend(w.patches);
            out.push_grown(*tag, w.grown);
        }
        Ok(out)
    }

    /// Whether a save writes collision compiled again: an edited `coll` BSP,
    /// a sculpted structure's level, or one with a solid added.
    pub fn compiles_collision(&self) -> bool {
        let coll = |o: &&Opened| matches!(o.source, Source::Coll { .. }) && self.state.get(o.target).is_some() && !self.is_apart(o.target);
        !self.state.levels.is_empty() || !self.state.boxes.is_empty() || self.opened.iter().filter(coll).any(|o| self.classify(o).0 != WriteClass::Unchanged)
    }

    /// The write class of an open target.
    pub fn class(&self, t: Target) -> Option<WriteClass> {
        self.find(t).map(|o| self.classify(o).0)
    }
}

/// Whose section a grown write is, and what its record holds of it.
enum Owner<'a> {
    /// `relists`: it wears a material the save adds to the structure's list,
    /// which a running game has once it reads the level again.
    Structure { relists: bool },
    /// With the bones its vertices name, when they changed.
    Model(Option<&'a Reskin>),
}

/// The writes of a model section whose block is in another cache, with
/// `data` of the same size: a block of this map's own, and the pointer word
/// to it. The block it was drawn from stays as it is, for the other maps.
fn own_writes(
    target: Target,
    no_append: Option<&str>,
    src: &SectionSource,
    record: &RecordAt,
    data: &SectionData,
    p: &mut Patches,
) -> Result<(), String> {
    let bytes = whole_block(src, data)?;
    if bytes == src.bytes {
        return Ok(());
    }
    if let Some(why) = no_append {
        return Err(format!("its raw block is in a shared cache, and this map cannot take a copy of its own: {why}"));
    }
    p.from_disc = true;
    p.appended.push(RawAppend {
        target,
        bytes,
        align: RAW_ALIGN,
        pointer_space: record.at.space,
        pointer_address: record.at.address + record.info as u32,
        old: src.block,
        old_size: src.block_size,
        writes: Vec::new(),
        reload: false,
    });
    Ok(())
}

/// A grown section's writes: over its old block when that is this map's and
/// the encoding still fits it (fixed patches), else a [`RawAppend`] with the
/// owner record's counts and block info sizes and the resource entries. Structure records
/// take the section info counts ([`Grown::structure_info`]); model section
/// records their vertex, triangle and part counts (`+4`, `+6`, `+8`) and,
/// when their bones changed, those ([`Reskin::record`]). A resource table
/// that got longer is a grown block of the owner's tag.
fn grown_writes(
    target: Target,
    no_append: Option<&str>,
    src: &SectionSource,
    record: &RecordAt,
    g: &Grown,
    owner: &Owner<'_>,
    p: &mut Patches,
) -> Result<(), String> {
    let mut rec = record.bytes.clone();
    match owner {
        Owner::Structure { .. } => {
            for (at, v) in g.structure_info() {
                put16(&mut rec, at, v);
            }
        }
        Owner::Model(skin) => {
            put16(&mut rec, 4, g.vertices as u16);
            put16(&mut rec, 6, (g.indices / 3) as u16);
            put16(&mut rec, 8, g.parts.len() as u16);
            if let Some(skin) = skin {
                skin.record(&mut rec);
            }
        }
    }
    let relists = matches!(owner, Owner::Structure { relists: true });
    if g.fits(src) && !src.is_away() && !relists {
        let runs = changed_runs(&src.bytes, &g.encoded.block);
        raw_writes(target, src, runs, &mut p.raw);
        diff_writes(record.at, &record.bytes, &rec, &mut p.tags);
        return Ok(());
    }
    if let Some(why) = no_append {
        return Err(format!(
            "a grown write needs new raw data, and this map cannot take it: {why}"
        ));
    }
    let info = record.info;
    let block_size =
        u32::try_from(g.encoded.block.len()).map_err(|_| "the section's block is too large")?;
    put32(&mut rec, info + 4, block_size);
    put32(&mut rec, info + 8, g.encoded.section_size);
    put32(&mut rec, info + 0xc, g.encoded.resource_size);
    let entries: Vec<u8> = g.encoded.resources.iter().flat_map(|r| r.encode()).collect();
    let mut writes = Vec::new();
    diff_writes(record.at, &record.bytes, &rec, &mut writes);
    let reload = entries.len() != record.resources.len();
    if !reload {
        diff_writes(record.resources_at, &record.resources, &entries, &mut writes);
    } else if record.at.space.is_none() {
        let table = GrownBlock {
            name: "resources",
            pair_space: None,
            pair: record.at.address + info as u32 + 0x10,
            count: g.encoded.resources.len() as u32,
            bytes: entries,
            align: GROWN_ALIGN,
        };
        p.push_grown(target.tag, vec![table]);
    } else {
        return Err("the section's resource table changed length".into());
    }
    p.from_disc |= src.is_away();
    p.appended.push(RawAppend {
        target,
        bytes: g.encoded.block.clone(),
        align: RAW_ALIGN,
        pointer_space: record.at.space,
        pointer_address: record.at.address + info as u32,
        old: src.block,
        old_size: src.block_size,
        writes,
        reload: reload || relists,
    });
    Ok(())
}

/// Whether a sky tag of the map draws model `id`.
fn drawn_by_a_sky<R: Read + Seek>(map: &mut Map<R>, id: TagId) -> bool {
    let skies: Vec<TagId> = map
        .tags()
        .iter()
        .filter(|t| t.group == FourCC(*b"sky ") && t.location.is_some())
        .map(|t| t.id)
        .collect();
    skies.into_iter().any(|sky| {
        map.read_tag_bytes(sky).ok().is_some_and(|b| {
            b.get(SKY_MODEL_DATUM..SKY_MODEL_DATUM + 4)
                .is_some_and(|w| TagId(u32_at(w, 0)) == id)
        })
    })
}

/// A render model's sections, records, compression box, sky use and
/// permutations' levels of detail.
fn model_source<R: Read + Seek>(
    map: &mut Map<R>,
    m: &RenderModelGeometry,
    space: AddressSpace,
) -> Result<ModelSource, Error> {
    let compression = m.compression.as_ref().map(|c| Compression {
        position: c.position_bounds,
        texcoord: c.texcoord_bounds,
    });
    let box_at = (m.header.compression_infos.count == 1)
        .then(|| field_at(map, space, m.header.compression_infos.address));
    let sections = m
        .sections
        .iter()
        .map(|s| {
            SectionSource::new(
                &s.geometry,
                &s.block,
                MODEL_SECTION,
                s.vertices.positions.clone(),
                false,
            )
        })
        .collect();
    let records = m
        .sections
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let address = m.header.sections.address + (i * MODEL_SECTION_RECORD) as u32;
            let record = record_at(map, space, address, MODEL_SECTION_RECORD, MODEL_BLOCK_INFO);
            // One in another cache is still drawn when its record does not read.
            if s.raw.file == ResourceFile::Local { record.map(Some) } else { Ok(record.ok()) }
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let mut lods = Vec::new();
    for r in &m.regions {
        for (j, p) in r.permutations.iter().enumerate() {
            let address = r.wire.permutations.address + (j * PERMUTATION_RECORD) as u32;
            let indices = p.lod_sections.map(|s| s.map_or(-1, |s| s as i16));
            lods.push((field_at(map, space, address), indices));
        }
    }
    Ok(ModelSource {
        tag: m.id,
        sections,
        records,
        compression,
        box_at,
        sky: drawn_by_a_sky(map, m.id),
        lods,
        node_maps: m.sections.iter().map(|s| s.node_map.clone()).collect(),
        rigid: m.sections.iter().map(|s| u8::try_from(s.wire.rigid_node).ok()).collect(),
        skeleton: rig::skeleton(m),
    })
}

#[path = "lod_auto.rs"]
mod lod_auto;
#[path = "bsp_step.rs"]
pub mod bsp_step;
#[path = "health.rs"]
pub mod health;
#[path = "surgery.rs"]
pub mod surgery;
#[path = "rig.rs"]
pub mod rig;
pub use lod_auto::{AutoLod, DEFAULT_LOD_RATIOS, lod_ratio};

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
