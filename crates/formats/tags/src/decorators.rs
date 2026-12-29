//! A level's plants: the decorator cache block of a structure BSP
//! (`sbsp +0x234`), read, added to and written back
//! (docs/formats/tags/decorator-cache.md).
//!
//! The block is an octree of 8-unit cells. A leaf names one **record** (a
//! raw geometry block with the instances and the quads baked from them) and
//! a run of **groups** (one set, class, variant and cluster each, with a
//! range of the record's instances, vertices and indices). [`PlantGrid`]
//! holds it so that a leaf nobody adds to keeps its record as it is, raw
//! block and all, and one that is added to gets a new raw block with
//! everything the old one held in front.
//!
//! What a plant looks like comes from its set ([`SetLook`], which the
//! caller has [`read_look`] read from the `DECR` tag and its shaders'
//! bitmaps): the quad's
//! size and corners, its texture rectangle and its baked colour are worked
//! out here as the shipped levels have them.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use map::TagId;
use map::build::{Block, RawId, RawRef};

use crate::bytes::{f32_at, i16_at, put_f32, put_u16, put_u32, u16_at, u32_at};
use crate::geometry::{
    GeometryBlockInfo, LoadedBlock, RawSource, ResourceKind, SectionLayout, TagView, load_block,
};
use crate::geometry_write::{ResourceData, SectionData, encode_section, pack_normpacked3, snorm16};
use crate::{Error, Result};

mod look;
pub use look::{MetadataBytes, read_look, read_look_at};

/// The `(count, address)` pair in the BSP's root.
pub const CACHE_BLOCK: usize = 0x234;
/// One cell's side in world units.
pub const CELL: f32 = 8.0;
/// The widest grid a shipped level has, in cells an axis.
pub const MAX_CELLS: u32 = 256;
/// Bytes a raw geometry block starts on a multiple of.
pub const RAW_ALIGN: u32 = 512;

const HEADER: usize = 0x30;
const RECORD: usize = 0x2c;
const GROUP: usize = 0x18;
const NODE: usize = 0x18;
const INSTANCE: usize = 0x18;
const NO_CHILD: u16 = 0xffff;
/// The record section's struct.
const SECTION: usize = 0x88;
/// The most of anything a group's signed 16-bit range can name.
const MOST: usize = i16::MAX as usize;

const SECTION_LAYOUT: SectionLayout = SectionLayout {
    section_size: SECTION as u32,
    parts: None,
    part_stride: 0x48,
    subparts: None,
    subpart_stride: 8,
    subparts_tile_indices: true,
    indices: None,
    vertex_buffers: 0x18,
    descriptor_stride: 0x20,
};

/// A BSP's bytes from its root, long enough to hold its cache block
/// wherever a build put it: a changed block is in the map's ordinary
/// metadata, past the BSP (`map::build::TagSet::bsp_arrays`), and what lies
/// between the two is left zero. A shipped BSP is read as it is.
pub fn read_bsp<R: std::io::Read + std::io::Seek>(
    map: &mut map::Map<R>,
    bsp: TagId,
) -> Result<Vec<u8>> {
    let root = map
        .tag(bsp)?
        .location
        .ok_or(map::Error::NoTagData)?
        .address;
    let mut bytes = map.read_tag_bytes(bsp)?;
    let Some(space) = map.metadata_space() else {
        return Ok(bytes);
    };
    if bytes.len() < CACHE_BLOCK + 8 {
        return Ok(bytes);
    }
    let (count, at) = (
        u32_at(&bytes, CACHE_BLOCK),
        u32_at(&bytes, CACHE_BLOCK + 4),
    );
    let past = |a: u32| a.checked_sub(space.virtual_base).filter(|n| *n < space.size);
    if count == 0 || at < root {
        return Ok(bytes);
    }
    let (Some(from), start) = (past(at), (at - root) as usize) else {
        return Ok(bytes);
    };
    if start < bytes.len() {
        return Ok(bytes);
    }
    // The block's arrays follow it, so its end is where the last tag is.
    let rest = map.read_file_range(
        space.file_offset + u64::from(from),
        u64::from(space.size - from),
    )?;
    bytes.resize(start, 0);
    bytes.extend(rest);
    Ok(bytes)
}

/// How a class of a set draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlantKind {
    /// A small model: nothing is baked but the instance.
    Model,
    /// A quad lying on the surface.
    Decal,
    /// A quad standing on the surface that turns to the camera: grass.
    Standing,
    /// A kind no shipped level draws from the cache (2, 3 and 5).
    Other(u8),
}

impl PlantKind {
    /// The kind a class's byte `+4` says.
    pub fn of(kind: u8) -> Self {
        match kind {
            0 => Self::Model,
            1 => Self::Decal,
            4 => Self::Standing,
            other => Self::Other(other),
        }
    }

    /// Whether [`PlantGrid::add`] can lay it.
    pub fn is_laid(self) -> bool {
        !matches!(self, Self::Other(_))
    }
}

/// One picture of a sprite sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlantSprite {
    /// Left, right, top and bottom in the image, 0 to 1.
    pub rect: [f32; 4],
    /// The registration point from the rectangle's left and top.
    pub registration: [f32; 2],
    /// The image's width and height in pixels.
    pub pixels: [f32; 2],
}

/// One variant of a class, with the pictures it may show.
#[derive(Clone, Debug, PartialEq)]
pub struct VariantLook {
    /// 1 stands along the surface's normal, 4 keeps a decal's top up.
    pub flags: u8,
    /// How often it is chosen against the class's others.
    pub weight: i8,
    /// The least and greatest size.
    pub size: [f32; 2],
    /// The two tints a plant lies between, `0x00RRGGBB`.
    pub tints: [u32; 2],
    /// How much of the ground's and of the light's colour it takes.
    pub takes: [f32; 2],
    /// Empty for a model.
    pub sprites: Vec<PlantSprite>,
}

/// One class of a set.
#[derive(Clone, Debug, PartialEq)]
pub struct ClassLook {
    pub kind: PlantKind,
    pub variants: Vec<VariantLook>,
}

/// A decorator set, as far as laying its plants goes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SetLook {
    pub classes: Vec<ClassLook>,
}

/// One plant to add.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plant {
    pub position: [f32; 3],
    /// The surface's normal there.
    pub up: [f32; 3],
    /// The turn about it, in radians.
    pub turn: f32,
    /// 0 the variant's least size, 1 its greatest.
    pub size: f32,
    /// 0 the variant's first tint, 1 its second.
    pub tint: f32,
    /// The class, or any the set has that can be laid.
    pub class: Option<u8>,
    /// The variant of [`Self::class`], or one by their weights.
    pub variant: Option<u8>,
    /// The BSP cluster the point is in.
    pub cluster: i16,
    /// What it is baked with, or as the shipped plant nearest it is.
    pub lit: Option<Lit>,
}

/// The light and ground a plant is baked with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lit {
    /// The colour of the ground, `0x00RRGGBB`.
    pub ground: u32,
    /// The light, `0x00RRGGBB`: the picture's own colour at half.
    pub light: u32,
    /// From 0.4 to 1 in a shipped level.
    pub fade: f32,
}

/// What stands for a neighbour where a level has none near: middle grey,
/// and a fade in the middle of what the shipped levels hold.
const UNLIT: Lit = Lit {
    ground: 0x0080_8080,
    light: 0x0080_8080,
    fade: 0.8,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Group {
    set: i8,
    class: u8,
    variant: u8,
    radius: u8,
    cluster: i16,
    /// First and count of the record's instances, vertices and indices.
    ranges: [i16; 6],
    centre: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Leaf {
    record: Option<usize>,
    groups: Vec<Group>,
}

/// One record: the shipped bytes, and the section once it is added to.
#[derive(Clone, Debug)]
struct Record {
    /// `None` for one this made.
    info: Option<(Vec<u8>, GeometryBlockInfo)>,
    section: Option<SectionData>,
    changed: bool,
}

/// One group's plants as the game draws them: what of its cell's record a
/// draw takes, on its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    /// The scenario's palette entry the set is.
    pub set: i8,
    pub class: u8,
    pub variant: u8,
    /// The least corner of the cell, which the instances' places are from.
    pub corner: [f32; 3],
    /// The middle of the plants, and how far the furthest is from it.
    pub centre: [f32; 3],
    pub radius: f32,
    /// [`Drawn::INSTANCE`] bytes a plant.
    pub instances: Vec<u8>,
    /// Four corners a plant in the kind's drawn stream. Empty for a model.
    pub vertices: Vec<u8>,
}

impl Drawn {
    /// Bytes an instance.
    pub const INSTANCE: usize = INSTANCE;

    /// How many plants there are.
    pub fn count(&self) -> usize {
        self.instances.len() / INSTANCE
    }

    /// The group without the plants that stand at `places`. Its bound stays,
    /// which still holds the rest.
    #[must_use]
    pub fn without(&self, places: &Places) -> Self {
        let count = self.count();
        let quad = self.vertices.len().checked_div(count).unwrap_or(0);
        let stays: Vec<bool> = self
            .instances
            .chunks_exact(INSTANCE)
            .map(|b| !places.has(unpack_position(u32_at(b, 4), self.corner)))
            .collect();
        let kept = |bytes: &[u8], stride: usize| -> Vec<u8> {
            let each = (0..count).filter(|i| stays[*i]);
            each.flat_map(|i| &bytes[i * stride..(i + 1) * stride])
                .copied()
                .collect()
        };
        Self {
            instances: kept(&self.instances, INSTANCE),
            vertices: kept(&self.vertices, quad),
            ..self.clone()
        }
    }
}

/// Where plants stand, to ask whether one stands there already. A cache
/// keeps a plant's place to a 1023rd of its cell, so two are the same place
/// when no axis has them further apart than that.
#[derive(Clone, Debug, Default)]
pub struct Places(HashMap<[i64; 3], Vec<[f32; 3]>>);

/// How far apart one place may be read and written.
const APART: f32 = CELL / 1023.0;

/// The side of the buckets [`Places`] sorts into, in world units: many times
/// [`APART`].
const BUCKET: f32 = 0.5;

impl Places {
    pub fn has(&self, p: [f32; 3]) -> bool {
        about(p).any(|near| {
            self.0.get(&bucket(near)).is_some_and(|held| {
                held.iter()
                    .any(|h| (0..3).all(|i| (h[i] - p[i]).abs() <= APART))
            })
        })
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl FromIterator<[f32; 3]> for Places {
    fn from_iter<T: IntoIterator<Item = [f32; 3]>>(places: T) -> Self {
        let mut out = Self::default();
        for p in places {
            out.0.entry(bucket(p)).or_default().push(p);
        }
        out
    }
}

fn bucket(p: [f32; 3]) -> [i64; 3] {
    p.map(|v| (v / BUCKET).floor() as i64)
}

/// The corners of the box that `p` may have been read or written in.
fn about(p: [f32; 3]) -> impl Iterator<Item = [f32; 3]> {
    (0..8).map(move |corner| {
        std::array::from_fn(|i| p[i] + if corner >> i & 1 == 0 { -APART } else { APART })
    })
}

impl PlantKind {
    /// The type and stride of the vertices a kind's quads are drawn from
    /// ([`Drawn::vertices`]); `None` for a kind with no quads.
    pub fn stream(self) -> Option<(u8, u8)> {
        Stream::of(self).map(|s| (s.descriptor[0], s.descriptor[1]))
    }
}

/// `plants` of the palette entry `set` as a build would lay them, for a
/// picture of them before one. They are lit by the nearest plant any of
/// `grids` has, and no grid is changed.
pub fn baked(
    set: i8,
    look: &SetLook,
    plants: &[Plant],
    grids: &mut [PlantGrid],
    raw: &mut dyn RawSource,
) -> Result<Vec<Drawn>> {
    let Some(first) = plants.first() else {
        return Ok(Vec::new());
    };
    if set < 0 {
        return bad("a decorator set outside the palette");
    }
    let mut own = PlantGrid::empty(first.position);
    if let Some(grid) = grids.first() {
        // In step with the cells a build puts them in.
        own.origin = grid.origin;
    }
    for plants in own.sorted(look, plants)? {
        let stands = plants[0].0.position;
        let mut near = Vec::new();
        for grid in grids.iter_mut() {
            if let Some(at) = cell_of(grid.origin, grid.cells, stands) {
                near.extend(grid.lit_near(at, raw)?);
            }
        }
        let at = own.reach(stands)?;
        own.lay(at, set, look, &plants, &near, raw)?;
    }
    let kind = |_, class: u8| look.classes.get(usize::from(class)).map(|c| c.kind);
    own.drawn(&kind, raw)
}

/// The decorator cache of one BSP.
#[derive(Clone, Debug)]
pub struct PlantGrid {
    origin: [f32; 3],
    cells: u32,
    records: Vec<Record>,
    /// By x, y and z from the grid's least corner.
    leaves: BTreeMap<[u32; 3], Leaf>,
}

/// The size, least corner and leaves of a grid of `cells` an axis.
fn cell_of(origin: [f32; 3], cells: u32, p: [f32; 3]) -> Option<[u32; 3]> {
    let mut at = [0; 3];
    for i in 0..3 {
        let v = ((p[i] - origin[i]) / CELL).floor() + (cells / 2) as f32;
        if !(0.0..cells as f32).contains(&v) {
            return None;
        }
        at[i] = v as u32;
    }
    Some(at)
}

fn bad<T>(why: &'static str) -> Result<T> {
    Err(Error::Invalid(why))
}

impl PlantGrid {
    /// The grid of a BSP with no plants at all, about `near`.
    pub fn empty(near: [f32; 3]) -> Self {
        Self {
            origin: near.map(|v| (v / CELL).round() * CELL),
            cells: 8,
            records: Vec::new(),
            leaves: BTreeMap::new(),
        }
    }

    /// Read a BSP's cache block. `None` when it has none, or the zeroed
    /// element a converted level keeps for the game to read.
    pub fn read(bsp: &TagView<'_>) -> Result<Option<Self>> {
        let root = bsp.at(0, CACHE_BLOCK + 8)?;
        let blocks = bsp.block(root, CACHE_BLOCK, HEADER)?;
        let head = match blocks.as_slice() {
            [] => return Ok(None),
            [one] => *one,
            _ => return bad("a BSP has one decorator cache block at most"),
        };
        if head.iter().all(|b| *b == 0) {
            return Ok(None);
        }
        let cells = u32_at(head, 0xc);
        if !cells.is_power_of_two() || !(2..=MAX_CELLS).contains(&cells) {
            return bad("the decorator grid's size is no power of two it knows");
        }
        if u32_at(head, 0x28) != 0 {
            return bad("the decorator cache block has a decal block nobody has read");
        }
        let records = bsp
            .block(head, 0x10, RECORD)?
            .into_iter()
            .map(|r| {
                Ok(Record {
                    info: Some((r.to_vec(), GeometryBlockInfo::decode(bsp, r, 0)?)),
                    section: None,
                    changed: false,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let groups = bsp.block(head, 0x18, GROUP)?;
        let nodes = bsp.block(head, 0x20, NODE)?;
        let mut out = Self {
            origin: [f32_at(head, 0), f32_at(head, 4), f32_at(head, 8)],
            cells,
            records,
            leaves: BTreeMap::new(),
        };
        let mut seen = vec![false; nodes.len()];
        if !nodes.is_empty() {
            out.walk(&nodes, &groups, &mut seen, 0, [0; 3], cells)?;
        }
        Ok(Some(out))
    }

    fn walk(
        &mut self,
        nodes: &[&[u8]],
        groups: &[&[u8]],
        seen: &mut [bool],
        at: usize,
        least: [u32; 3],
        side: u32,
    ) -> Result<()> {
        let Some(node) = nodes.get(at) else {
            return bad("a decorator cell's child is past the block");
        };
        if std::mem::replace(&mut seen[at], true) {
            return bad("a decorator cell has two parents");
        }
        let count = i16_at(node, 0x12);
        if side > 1 {
            if count > 0 {
                return bad("a decorator cell above the leaves has groups of its own");
            }
            let half = side / 2;
            for bit in 0..8u32 {
                let child = u16_at(node, bit as usize * 2);
                if child != NO_CHILD {
                    let step = [bit >> 2 & 1, bit >> 1 & 1, bit & 1];
                    let least = std::array::from_fn(|i| least[i] + step[i] * half);
                    self.walk(nodes, groups, seen, usize::from(child), least, half)?;
                }
            }
            return Ok(());
        }
        if (0..8).any(|i| u16_at(node, i * 2) != NO_CHILD) {
            return bad("a decorator cell is divided past its leaves");
        }
        let record = i16_at(node, 0x10);
        if record >= 0 && record as usize >= self.records.len() {
            return bad("a decorator cell's record is past the block");
        }
        let mut leaf = Leaf {
            record: (record >= 0).then_some(record as usize),
            groups: Vec::new(),
        };
        let first = u32_at(node, 0x14) as usize;
        for i in 0..count.max(0) as usize {
            let Some(g) = groups.get(first + i) else {
                return bad("a decorator cell's groups are past the block");
            };
            if i16_at(g, 6) != record {
                return bad("a decorator group names another record than its cell");
            }
            leaf.groups.push(Group {
                set: g[0] as i8,
                class: g[1],
                variant: g[2],
                radius: g[3],
                cluster: i16_at(g, 4),
                ranges: std::array::from_fn(|i| i16_at(g, 8 + i * 2)),
                centre: u32_at(g, 0x14),
            });
        }
        self.leaves.insert(least, leaf);
        Ok(())
    }

    /// How many plants the level has.
    pub fn count(&self) -> usize {
        let of = |l: &Leaf| {
            l.groups
                .iter()
                .map(|g| g.ranges[1].max(0) as usize)
                .sum::<usize>()
        };
        self.leaves.values().map(of).sum()
    }

    /// Reads every cell's record once, whatever comes of it. Where a read may
    /// come up short and be asked for ([`Self::positions`] stops at the first
    /// that does), this asks for them all.
    pub fn touch(&mut self, raw: &mut dyn RawSource) {
        let records: Vec<usize> = self.leaves.values().filter_map(|leaf| leaf.record).collect();
        for record in records {
            let _ = self.section(record, raw);
        }
    }

    /// Where every plant stands, with its set, for a view of the level.
    pub fn positions(&mut self, raw: &mut dyn RawSource) -> Result<Vec<(i8, [f32; 3])>> {
        let mut out = Vec::new();
        for at in self.leaves.keys().copied().collect::<Vec<_>>() {
            out.extend(self.positions_in(at, raw)?);
        }
        Ok(out)
    }

    /// Where the plants of `set` stand in the cells of `points`. No other
    /// cell is read.
    pub fn places(
        &mut self,
        set: i8,
        points: impl IntoIterator<Item = [f32; 3]>,
        raw: &mut dyn RawSource,
    ) -> Result<Places> {
        let cells: BTreeSet<[u32; 3]> = points
            .into_iter()
            .flat_map(about)
            .filter_map(|p| cell_of(self.origin, self.cells, p))
            .collect();
        let mut out = Vec::new();
        for at in cells {
            let stood = self.positions_in(at, raw)?;
            out.extend(stood.into_iter().filter(|(of, _)| *of == set).map(|s| s.1));
        }
        Ok(out.into_iter().collect())
    }

    fn positions_in(
        &mut self,
        at: [u32; 3],
        raw: &mut dyn RawSource,
    ) -> Result<Vec<(i8, [f32; 3])>> {
        let mut out = Vec::new();
        let Some(leaf) = self.leaves.get(&at).cloned() else {
            return Ok(out);
        };
        let Some(record) = leaf.record else {
            return Ok(out);
        };
        let corner = self.corner(at);
        let instances = self.instances(record, raw)?;
        for g in &leaf.groups {
            let first = g.ranges[0].max(0) as usize;
            for i in first..first + g.ranges[1].max(0) as usize {
                let Some(b) = instances.get(i * INSTANCE..(i + 1) * INSTANCE) else {
                    return bad("a decorator group's plants are past its record");
                };
                out.push((g.set, unpack_position(u32_at(b, 4), corner)));
            }
        }
        Ok(out)
    }

    /// Every group the game draws, as it draws it. `kind` says how a set's
    /// class draws; a group of one it does not know, and of a kind no
    /// shipped level draws from the cache, is left out.
    pub fn drawn(
        &mut self,
        kind: &dyn Fn(i8, u8) -> Option<PlantKind>,
        raw: &mut dyn RawSource,
    ) -> Result<Vec<Drawn>> {
        let mut out = Vec::new();
        for (at, leaf) in self.leaves.clone() {
            let Some(record) = leaf.record else { continue };
            let corner = self.corner(at);
            for g in &leaf.groups {
                let Some(kind) = kind(g.set, g.class).filter(|k| k.is_laid()) else {
                    continue;
                };
                if g.cluster < 0 || g.ranges[1] <= 0 {
                    continue;
                }
                let s = self.section(record, raw)?;
                let part = |bytes: Option<&[u8]>, range: usize, stride: usize| {
                    let [first, count] = [g.ranges[range], g.ranges[range + 1]]
                        .map(|v| usize::from(v.max(0) as u16) * stride);
                    bytes
                        .and_then(|b| b.get(first..first + count))
                        .map(<[u8]>::to_vec)
                        .ok_or(Error::Invalid(
                            "a decorator group's plants are past its record",
                        ))
                };
                let instances = part(s.resource(ResourceKind::Block, 0, 0), 0, INSTANCE)?;
                let vertices = match Stream::of(kind) {
                    Some(stream) => {
                        let field = stream.source + 16;
                        let at = usize::from(field);
                        let descriptor = s.section.get(at..at + 12);
                        if !descriptor
                            .is_some_and(|d| d[..2] == stream.descriptor && u32_at(d, 8) == 0)
                        {
                            return bad("a decorator record's quads are in another format");
                        }
                        let bytes = s
                            .resources
                            .iter()
                            .find(|r| r.kind == ResourceKind::VertexBuffer && r.field == field)
                            .and_then(|r| r.bytes.as_deref());
                        part(bytes, 2, usize::from(stream.descriptor[1]))?
                    }
                    None => Vec::new(),
                };
                out.push(Drawn {
                    set: g.set,
                    class: g.class,
                    variant: g.variant,
                    corner,
                    centre: unpack_position(g.centre, corner),
                    radius: f32::from(g.radius) * CELL / 255.0,
                    instances,
                    vertices,
                });
            }
        }
        Ok(out)
    }

    /// The least corner of a leaf.
    fn corner(&self, at: [u32; 3]) -> [f32; 3] {
        std::array::from_fn(|i| self.origin[i] + (at[i] as f32 - (self.cells / 2) as f32) * CELL)
    }

    /// Double the grid until it holds `p`. Every leaf stays where it is.
    fn reach(&mut self, p: [f32; 3]) -> Result<[u32; 3]> {
        if !p.iter().all(|v| v.is_finite()) {
            return bad("a plant stands nowhere");
        }
        loop {
            if let Some(at) = cell_of(self.origin, self.cells, p) {
                return Ok(at);
            }
            if self.cells >= MAX_CELLS {
                return bad("a plant is further out than the game's decorator grid reaches");
            }
            let by = self.cells / 2;
            self.cells *= 2;
            self.leaves = std::mem::take(&mut self.leaves)
                .into_iter()
                .map(|(at, leaf)| (at.map(|v| v + by), leaf))
                .collect();
        }
    }

    /// The section of a record, read from its raw block the first time.
    fn section(&mut self, record: usize, raw: &mut dyn RawSource) -> Result<&mut SectionData> {
        let r = &mut self.records[record];
        if r.section.is_none() {
            let loaded: Option<LoadedBlock> = match &r.info {
                Some((_, info)) => load_block(info, raw)?,
                None => None,
            };
            r.section = Some(match loaded {
                // Laid out anew: nothing of the old framing is kept.
                Some(block) => {
                    let read = SectionData::from_block(&block);
                    SectionData::new(read.section, read.resources)
                }
                None => SectionData::new(vec![0; SECTION], Vec::new()),
            });
        }
        Ok(r.section.as_mut().expect("just set"))
    }

    fn instances(&mut self, record: usize, raw: &mut dyn RawSource) -> Result<Vec<u8>> {
        let s = self.section(record, raw)?;
        Ok(s.resource(ResourceKind::Block, 0, 0)
            .unwrap_or_default()
            .to_vec())
    }

    /// The light, ground and fade of the plants in the cells about `at`,
    /// with where each stands.
    fn lit_near(&mut self, at: [u32; 3], raw: &mut dyn RawSource) -> Result<Vec<([f32; 3], Lit)>> {
        let mut out = Vec::new();
        for step in 0..27u32 {
            let step = [step / 9, step / 3 % 3, step % 3];
            let Some(at) = (0..3)
                .map(|i| (at[i] + step[i]).checked_sub(1))
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let at = [at[0], at[1], at[2]];
            let Some(record) = self.leaves.get(&at).and_then(|l| l.record) else {
                continue;
            };
            let corner = self.corner(at);
            for b in self.instances(record, raw)?.chunks_exact(INSTANCE) {
                let lit = Lit {
                    ground: u32_at(b, 8),
                    light: u32_at(b, 0xc),
                    fade: f32_at(b, 0x14),
                };
                out.push((unpack_position(u32_at(b, 4), corner), lit));
            }
        }
        Ok(out)
    }

    /// Add `plants` of the scenario's decorator palette entry `set`. All of
    /// them are laid or none is.
    pub fn add(
        &mut self,
        set: i8,
        look: &SetLook,
        plants: &[Plant],
        raw: &mut dyn RawSource,
    ) -> Result<()> {
        if set < 0 {
            return bad("a decorator set outside the palette");
        }
        let mut next = self.clone();
        for plants in next.sorted(look, plants)? {
            let at = next.reach(plants[0].0.position)?;
            let near = if plants.iter().all(|(p, ..)| p.lit.is_some()) {
                Vec::new()
            } else {
                next.lit_near(at, raw)?
            };
            next.lay(at, set, look, &plants, &near, raw)?;
        }
        *self = next;
        Ok(())
    }

    /// `plants` by the cell each stands in, with the class and variant it
    /// is of. The grid grows to hold them all.
    fn sorted(&mut self, look: &SetLook, plants: &[Plant]) -> Result<Vec<Vec<(Plant, u8, u8)>>> {
        let mut by_cell: BTreeMap<[i64; 3], Vec<(Plant, u8, u8)>> = BTreeMap::new();
        for p in plants {
            if p.cluster < 0 {
                return bad("a plant stands outside the level");
            }
            self.reach(p.position)?;
            let (class, variant) = choose(look, p)?;
            // By the world, as the grid may still grow.
            let cell =
                std::array::from_fn(|i| ((p.position[i] - self.origin[i]) / CELL).floor() as i64);
            by_cell.entry(cell).or_default().push((*p, class, variant));
        }
        Ok(by_cell.into_values().collect())
    }

    /// Lay `plants` in the cell `at`, each lit as it says or as the nearest
    /// of `near`.
    fn lay(
        &mut self,
        at: [u32; 3],
        set: i8,
        look: &SetLook,
        plants: &[(Plant, u8, u8)],
        near: &[([f32; 3], Lit)],
        raw: &mut dyn RawSource,
    ) -> Result<()> {
        let corner = self.corner(at);
        let record = match self.leaves.get(&at).and_then(|l| l.record) {
            Some(r) => r,
            None => {
                if self.records.len() >= MOST {
                    return bad("the level's plants need more records than the format holds");
                }
                self.records.push(Record {
                    info: None,
                    section: None,
                    changed: true,
                });
                self.records.len() - 1
            }
        };
        let mut section = self.section(record, raw)?.clone();
        let mut runs: BTreeMap<(u8, u8, i16), Vec<&Plant>> = BTreeMap::new();
        for (p, class, variant) in plants {
            runs.entry((*class, *variant, p.cluster))
                .or_default()
                .push(p);
        }
        let mut groups = Vec::new();
        for ((class, variant, cluster), plants) in runs {
            let c = &look.classes[usize::from(class)];
            let v = &c.variants[usize::from(variant)];
            let first = {
                let into = resource(&mut section, ResourceKind::Block, 0, INSTANCE as u16);
                into.len() / INSTANCE
            };
            let stream = Stream::of(c.kind);
            let (vertex, index) = match &stream {
                Some(s) => {
                    let vertices = resource(&mut section, ResourceKind::Block, s.source, s.wide);
                    let vertex = vertices.len() / usize::from(s.wide);
                    let indices = resource(&mut section, ResourceKind::Block, s.source + 8, 2);
                    (vertex, indices.len() / 2)
                }
                None => (0, 0),
            };
            let mut box_ = [[f32::MAX; 3], [f32::MIN; 3]];
            let mut stood = Vec::with_capacity(plants.len());
            for (i, p) in plants.iter().enumerate() {
                let lit = p.lit.unwrap_or_else(|| {
                    near.iter()
                        .min_by(|a, b| away(a.0, p.position).total_cmp(&away(b.0, p.position)))
                        .map_or(UNLIT, |(_, lit)| *lit)
                });
                let (bytes, laid) = instance(p, class, variant, v, corner, lit);
                resource(&mut section, ResourceKind::Block, 0, INSTANCE as u16)
                    .extend_from_slice(&bytes);
                for k in 0..3 {
                    box_[0][k] = box_[0][k].min(laid.position[k]);
                    box_[1][k] = box_[1][k].max(laid.position[k]);
                }
                stood.push(laid.position);
                if let Some(s) = &stream {
                    let Some(sprite) = pick(&v.sprites, hash(p.position, 1)) else {
                        return bad("the set's picture has no sprites");
                    };
                    for corner in corners(c.kind, v, &laid, sprite) {
                        let wide = resource(&mut section, ResourceKind::Block, s.source, s.wide);
                        corner.wide(c.kind, wide);
                        let drawn = resource(
                            &mut section,
                            ResourceKind::VertexBuffer,
                            s.source + 16,
                            0xffff,
                        );
                        corner.drawn(c.kind, drawn);
                    }
                    let base = vertex + i * 4;
                    let indices = resource(&mut section, ResourceKind::Block, s.source + 8, 2);
                    for step in [0, 2, 1, 2, 0, 3] {
                        let v = u16::try_from(base + step).map_err(|_| Error::Invalid(FULL))?;
                        indices.extend_from_slice(&v.to_le_bytes());
                    }
                }
            }
            if let Some(s) = &stream {
                let at = usize::from(s.source) + 16;
                section.section[at..at + 2].copy_from_slice(&s.descriptor);
            }
            let centre = std::array::from_fn(|k| (box_[0][k] + box_[1][k]) / 2.0);
            let far = stood
                .iter()
                .map(|p| away(*p, centre).sqrt())
                .fold(0.0f32, f32::max);
            let n = plants.len();
            let quads = if stream.is_some() { n } else { 0 };
            let ranges = [first, n, vertex, quads * 4, index, quads * 6];
            if ranges.chunks(2).any(|r| r[0] + r[1] > MOST) {
                return bad(FULL);
            }
            groups.push(Group {
                set,
                class,
                variant,
                radius: ((far + 1.0) * 255.0 / CELL).clamp(0.0, 255.0) as u8,
                cluster,
                ranges: ranges.map(|v| v as i16),
                centre: pack_position(centre, corner),
            });
        }
        let r = &mut self.records[record];
        r.section = Some(section);
        r.changed = true;
        let leaf = self.leaves.entry(at).or_default();
        leaf.record = Some(record);
        leaf.groups.extend(groups);
        if leaf.groups.len() > MOST {
            return bad(FULL);
        }
        Ok(())
    }

    /// The cache block as a tree to write, one element. `owner` is the BSP;
    /// `raw` takes each new raw block ([`map::build::TagSet::add_raw`], on
    /// [`RAW_ALIGN`]).
    pub fn block(&self, owner: TagId, raw: &mut dyn FnMut(Vec<u8>) -> RawId) -> Result<Block> {
        let mut head = Block::zeroed(HEADER);
        for i in 0..3 {
            put_f32(&mut head.bytes, i * 4, self.origin[i]);
        }
        put_u32(&mut head.bytes, 0xc, self.cells);

        let mut records = Block::zeroed(self.records.len() * RECORD);
        for (i, r) in self.records.iter().enumerate() {
            let at = i * RECORD;
            let resources = match (&r.info, r.changed) {
                (Some((bytes, info)), false) => {
                    records.bytes[at..at + RECORD].copy_from_slice(bytes);
                    info.resources.clone()
                }
                _ => {
                    let empty = SectionData::new(vec![0; SECTION], Vec::new());
                    let made =
                        encode_section(&SECTION_LAYOUT, r.section.as_ref().unwrap_or(&empty))?;
                    put_u32(&mut records.bytes, at + 4, made.block.len() as u32);
                    put_u32(&mut records.bytes, at + 8, made.section_size);
                    put_u32(&mut records.bytes, at + 0xc, made.resource_size);
                    put_u32(&mut records.bytes, at + 0x18, owner.0);
                    put_u16(&mut records.bytes, at + 0x1c, 36);
                    records.bytes[at + 0x1f] = 1;
                    put_u32(&mut records.bytes, at + 0x20, u32::MAX);
                    records.raw(at as u32, RawRef::Local(raw(made.block)));
                    made.resources
                }
            };
            records.bytes[at + 0x10..at + 0x18].fill(0);
            if !resources.is_empty() {
                let bytes = resources.iter().flat_map(|r| r.encode()).collect();
                records.block(at as u32 + 0x10, resources.len() as u32, Block::new(bytes));
            }
        }

        let mut groups = Vec::new();
        let mut nodes = Vec::new();
        if !self.leaves.is_empty() {
            let leaves: Vec<_> = self.leaves.iter().collect();
            self.node(&leaves, [0; 3], self.cells, &mut nodes, &mut groups)?;
        }
        let mut put = |at: u32, count: usize, block: Block| {
            if count > 0 {
                head.block(at, count as u32, block);
            }
        };
        put(0x10, self.records.len(), records);
        put(0x18, groups.len() / GROUP, Block::new(groups));
        put(0x20, nodes.len() / NODE, Block::new(nodes));
        Ok(head)
    }

    /// Write the cell of `side` leaves an axis from `least`, then its
    /// children, and give its place.
    fn node(
        &self,
        leaves: &[(&[u32; 3], &Leaf)],
        least: [u32; 3],
        side: u32,
        nodes: &mut Vec<u8>,
        groups: &mut Vec<u8>,
    ) -> Result<u16> {
        let at = nodes.len();
        let index = u16::try_from(at / NODE)
            .ok()
            .filter(|i| *i != NO_CHILD)
            .ok_or(Error::Invalid(
                "the level's plants cover more cells than the format holds",
            ))?;
        nodes.extend_from_slice(&[0xff; 0x12]);
        nodes.extend_from_slice(&[0, 0, 0xff, 0xff, 0xff, 0xff]);
        if side == 1 {
            let leaf = leaves[0].1;
            let record = leaf.record.map_or(-1, |r| r as i16);
            put_u16(nodes, at + 0x10, record as u16);
            put_u16(nodes, at + 0x12, leaf.groups.len() as u16);
            if !leaf.groups.is_empty() {
                put_u32(nodes, at + 0x14, (groups.len() / GROUP) as u32);
            }
            for g in &leaf.groups {
                groups.extend_from_slice(&[g.set as u8, g.class, g.variant, g.radius]);
                groups.extend_from_slice(&g.cluster.to_le_bytes());
                groups.extend_from_slice(&record.to_le_bytes());
                for v in g.ranges {
                    groups.extend_from_slice(&v.to_le_bytes());
                }
                groups.extend_from_slice(&g.centre.to_le_bytes());
            }
            return Ok(index);
        }
        let half = side / 2;
        for bit in 0..8u32 {
            let step = [bit >> 2 & 1, bit >> 1 & 1, bit & 1];
            let from: [u32; 3] = std::array::from_fn(|i| least[i] + step[i] * half);
            let inside: Vec<_> = leaves
                .iter()
                .filter(|(at, _)| (0..3).all(|i| (from[i]..from[i] + half).contains(&at[i])))
                .copied()
                .collect();
            if !inside.is_empty() {
                let child = self.node(&inside, from, half, nodes, groups)?;
                put_u16(nodes, at + bit as usize * 2, child);
            }
        }
        Ok(index)
    }
}

const FULL: &str = "an 8-unit cell of the level has more plants than the format holds";

/// Where a kind's quads are in the section: the wide vertices at `source`,
/// the indices 8 after and the drawn stream 16 after.
struct Stream {
    source: u16,
    wide: u16,
    /// The drawn stream's type and stride.
    descriptor: [u8; 2],
}

impl Stream {
    fn of(kind: PlantKind) -> Option<Self> {
        match kind {
            PlantKind::Decal => Some(Self {
                source: 8,
                wide: 32,
                descriptor: [0x35, 0x14],
            }),
            PlantKind::Standing => Some(Self {
                source: 72,
                wide: 48,
                descriptor: [0x37, 0x1c],
            }),
            PlantKind::Model | PlantKind::Other(_) => None,
        }
    }
}

/// The bytes of a resource, added in field order when the section has none.
fn resource(s: &mut SectionData, kind: ResourceKind, field: u16, secondary: u16) -> &mut Vec<u8> {
    let at = match s.resources.iter().position(|r| r.field == field) {
        Some(at) => at,
        None => {
            let at = s.resources.partition_point(|r| r.field < field);
            s.resources.insert(
                at,
                ResourceData {
                    kind,
                    unknown_1: 2,
                    field,
                    secondary,
                    bytes: None,
                    declared_size: 0,
                },
            );
            at
        }
    };
    s.resources[at].bytes.get_or_insert_with(Vec::new)
}

fn away(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

/// A number from where a plant stands, so one place always gets one plant.
fn hash(p: [f32; 3], salt: u32) -> u32 {
    let mut h = 0x811c_9dc5u32 ^ salt.wrapping_mul(0x9e37_79b9);
    for v in p {
        h = (h ^ v.to_bits()).wrapping_mul(0x0100_0193);
        h ^= h >> 15;
    }
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^ h >> 13
}

fn pick<T>(from: &[T], by: u32) -> Option<&T> {
    from.get((by as usize).checked_rem(from.len())?)
}

/// The class and variant a plant is of.
fn choose(look: &SetLook, p: &Plant) -> Result<(u8, u8)> {
    let mut from = Vec::new();
    for (c, class) in look.classes.iter().enumerate() {
        if p.class.is_some_and(|want| usize::from(want) != c) {
            continue;
        }
        if !class.kind.is_laid() {
            if p.class.is_some() {
                return bad("a decorator class of a kind no level draws from its cache");
            }
            continue;
        }
        for (v, variant) in class.variants.iter().enumerate() {
            // The instance word holds 3 bits of class and 6 of variant.
            if c < 8 && v < 64 && p.variant.is_none_or(|want| usize::from(want) == v) {
                from.push((c as u8, v as u8, u32::from(variant.weight.max(0) as u8)));
            }
        }
    }
    if from.is_empty() {
        return bad("the decorator set has no such class or variant to lay");
    }
    let total: u32 = from.iter().map(|f| f.2).sum();
    let by = hash(p.position, 0);
    if total == 0 {
        let &(c, v, _) = pick(&from, by).expect("not empty");
        return Ok((c, v));
    }
    let mut left = by % total;
    for (c, v, weight) in &from {
        if left < *weight {
            return Ok((*c, *v));
        }
        left -= weight;
    }
    unreachable!("the weights sum to their total")
}

fn part(v: f32, most: u32) -> u32 {
    (v.clamp(0.0, 1.0) * most as f32).round() as u32
}

/// 10 bits of x and y and 12 of z, across the cell from its least corner.
fn pack_position(p: [f32; 3], corner: [f32; 3]) -> u32 {
    let at = |i: usize, most| part((p[i] - corner[i]) / CELL, most);
    at(0, 1023) | at(1, 1023) << 10 | at(2, 4095) << 20
}

fn unpack_position(word: u32, corner: [f32; 3]) -> [f32; 3] {
    let at = |v: u32, most: f32| v as f32 * CELL / most;
    [
        corner[0] + at(word & 1023, 1023.0),
        corner[1] + at(word >> 10 & 1023, 1023.0),
        corner[2] + at(word >> 20, 4095.0),
    ]
}

fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let long = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    (long.is_finite() && long > 1e-4).then(|| v.map(|x| x / long))
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `v` without its part along the unit `n`, made a unit.
fn flat(v: [f32; 3], n: [f32; 3]) -> Option<[f32; 3]> {
    let along: f32 = (0..3).map(|i| v[i] * n[i]).sum();
    unit(std::array::from_fn(|i| v[i] - n[i] * along))
}

/// A plant as its instance rounds it, which the quad is made from.
struct Laid {
    position: [f32; 3],
    normal: [f32; 3],
    turn: f32,
    size: f32,
    colour: u32,
}

fn instance(
    p: &Plant,
    class: u8,
    variant: u8,
    look: &VariantLook,
    corner: [f32; 3],
    lit: Lit,
) -> ([u8; INSTANCE], Laid) {
    const UP: [f32; 3] = [0.0, 0.0, 1.0];
    let normal = unit(p.up).unwrap_or(UP);
    let stands = if look.flags & 1 != 0 { normal } else { UP };
    let turn = part(
        p.turn.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU,
        15,
    );
    let tint = part(p.tint, 7);
    let size = part(p.size, 15);
    let up = stands.map(|v| part((v + 1.0) / 2.0, 15));
    let word = u32::from(class & 7)
        | u32::from(variant & 63) << 3
        | turn << 9
        | tint << 13
        | size << 16
        | up[0] << 20
        | up[1] << 24
        | up[2] << 28;
    let position = pack_position(p.position, corner);
    let of = |v: f32, most| part((v + 1.0) / 2.0, most);
    let packed = of(normal[0], 2047) | of(normal[1], 2047) << 11 | of(normal[2], 1023) << 22;
    let mut b = [0; INSTANCE];
    put_u32(&mut b, 0, word);
    put_u32(&mut b, 4, position);
    put_u32(&mut b, 8, lit.ground);
    put_u32(&mut b, 0xc, lit.light);
    put_u32(&mut b, 0x10, packed);
    put_f32(&mut b, 0x14, lit.fade);
    let [least, most] = look.size;
    let laid = Laid {
        position: unpack_position(position, corner),
        normal,
        turn: turn as f32 / 15.0 * std::f32::consts::TAU,
        size: least + (most - least) * size as f32 / 15.0,
        colour: colour(look, tint as f32 / 7.0, lit),
    };
    (b, laid)
}

/// The colour baked into a plant's corners: its tint by the ground's colour
/// and the light, each as far as the variant takes it.
fn colour(look: &VariantLook, tint: f32, lit: Lit) -> u32 {
    let [ground, light] = look.takes.map(|v| v.clamp(0.0, 1.0));
    let mut out = 0;
    for shift in [16, 8, 0] {
        let of = |c: u32| (c >> shift & 0xff) as f32 / 255.0;
        let own = of(look.tints[0]) * (1.0 - tint) + of(look.tints[1]) * tint;
        let v = (of(lit.ground) * ground + 1.0 - ground)
            * own
            * (of(lit.light) * light + (1.0 - light) * 0.5);
        out |= part(v, 255) << shift;
    }
    out
}

/// One corner of a plant's quad.
struct Corner {
    /// The corner of a decal, the foot of a standing plant.
    position: [f32; 3],
    /// Across and up from the foot, of a standing plant.
    offset: [f32; 2],
    uv: [f32; 2],
    colour: u32,
}

/// The four corners, in the order the shipped levels have them.
fn corners(kind: PlantKind, look: &VariantLook, p: &Laid, sprite: &PlantSprite) -> [Corner; 4] {
    // A pixel is 1/256 of a world unit at size 1.
    let [w, h] = sprite.pixels.map(|v| v / 256.0 * p.size);
    let [left, right, top, bottom] = sprite.rect;
    let [x, y] = sprite.registration;
    let (l, r) = (-x * w, (right - left - x) * w);
    let (t, b) = (y * h, (y - (bottom - top)) * h);
    let quad = if kind == PlantKind::Standing {
        [
            (l, left, b, bottom),
            (l, left, t, top),
            (r, right, t, top),
            (r, right, b, bottom),
        ]
    } else {
        [
            (r, right, t, top),
            (r, right, b, bottom),
            (l, left, b, bottom),
            (l, left, t, top),
        ]
    };
    let n = p.normal;
    let upright = (look.flags & 4 != 0)
        .then(|| flat([0.0, 0.0, 1.0], n))
        .flatten();
    let (across, up) = match upright {
        Some(up) => (cross(up, n), up),
        None => {
            let x = flat([1.0, 0.0, 0.0], n)
                .or_else(|| flat([0.0, 1.0, 0.0], n))
                .unwrap_or([1.0, 0.0, 0.0]);
            let y = cross(n, x);
            let (sin, cos) = p.turn.sin_cos();
            let across = std::array::from_fn(|i| x[i] * cos + y[i] * sin);
            (across, cross(n, across))
        }
    };
    quad.map(|(a, u, z, v)| Corner {
        position: if kind == PlantKind::Standing {
            p.position
        } else {
            std::array::from_fn(|i| p.position[i] + across[i] * a + up[i] * z)
        },
        offset: [a, z],
        uv: [u, v],
        colour: p.colour,
    })
}

impl Corner {
    fn floats(out: &mut Vec<u8>, v: &[f32]) {
        for v in v {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }

    /// The wide vertex the game keeps beside the drawn one.
    fn wide(&self, kind: PlantKind, out: &mut Vec<u8>) {
        Self::floats(out, &self.position);
        if kind == PlantKind::Standing {
            Self::floats(out, &[0.0, self.offset[0], self.offset[1], 0.0, 0.0, 1.0]);
            Self::floats(out, &self.uv);
        } else {
            Self::floats(out, &self.uv);
            out.extend_from_slice(&[0; 8]);
        }
        out.extend_from_slice(&self.colour.to_le_bytes());
    }

    /// The vertex that draws.
    fn drawn(&self, kind: PlantKind, out: &mut Vec<u8>) {
        Self::floats(out, &self.position);
        if kind == PlantKind::Standing {
            for v in [[0.0, self.offset[0], self.offset[1]], [0.0, 0.0, 1.0]] {
                out.extend_from_slice(&pack_normpacked3(v).to_le_bytes());
            }
        }
        for v in self.uv {
            out.extend_from_slice(&snorm16(v).to_le_bytes());
        }
        out.extend_from_slice(&self.colour.to_le_bytes());
    }
}

#[cfg(test)]
#[path = "decorators_tests.rs"]
mod tests;
