//! The decals a level's structures place, built as the game builds them
//! when a cluster comes into play (`DECAL_CREATE` `0x17e670`, its scenario
//! route; docs/engine/sim-effects/decal-builder-port.md), but for every
//! cluster at once and with no game.
//!
//! ```text
//!  sbsp +0xf4 placements, scnr +0x140 palette ─> Shot: where, which way, deca
//!  sbsp collision, instanced geometry's ───────> Level: the surface it meets
//!                      │
//!                      v
//!  sim_effects::decal_build: setup, frame, gather, emit ─> decal store
//!                      │
//!                      v
//!  scene_extract::decals ─> FrameScene, a view a structure
//! ```
//!
//! The store's limits are raised to the level's, since the game holds only
//! the clusters in play. A decal is linked in its own cluster and not in
//! those it reaches into: every cluster is drawn.

use std::collections::{HashMap, HashSet};
use std::fmt::Display;
use std::sync::Arc;

use frame_scene::builder::SceneBuilder;
use frame_scene::{FrameScene, RenderCamera, SceneId, Stamp, ViewKey, ViewKind};
use map::NativeMap;
use scene_extract::decals::{Source, extract_from};
use sim_effects::decal_build::emit::{DecalShade, EmitArgs, Shade, emit};
use sim_effects::decal_build::frame::frame_build_own;
use sim_effects::decal_build::gather::{GatherArgs, gather};
use sim_effects::decal_build::setup::{SetupArgs, setup};
use sim_effects::decal_build::{
    Basis, Bitmap, CallerWords, ClipScratch, ClusterId, DecalRng, DecalTag, DecalWorld, DrawCache,
    EdgeId, EdgeInfo, Fpu, Frame, GameTime, Image, Placement, PlaneId, Refusal, Sequence, Sprite,
    SurfaceId, SurfaceInfo, VertexId, WorkList,
};
use sim_effects::decals::{Allocator, DecalLimits, Decals, NONE};
use tags::collision::Bsp;
use tags::geometry::TagView;
use tags::pathfinding::SBSP_COLLISION_FIELD;
use tags::structure::{
    InstancedGeometryDefinition, InstancedGeometryInstance, instance_definitions,
};
use tags_material::ShaderLibrary;

use super::{tag_address, word};

/// The decals of a level, a view a structure, and what is missing of them.
pub struct Placed {
    pub scene: Arc<FrameScene>,
    pub gaps: Vec<String>,
}

/// A decal thrown at a level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub position: [f32; 3],
    /// Into the surface it lands on.
    pub direction: [f32; 3],
    /// Its `deca` tag's datum.
    pub tag: u32,
    /// The cluster it stands in.
    pub cluster: u16,
}

/// `scnr`: the scenario's root and its decal palette, a `deca` reference an
/// element.
const SCENARIO_ROOT: usize = 0x218;
const PALETTE: usize = 0x140;
const PALETTE_SIZE: usize = 8;
/// `sbsp`: the clusters, each with its run of the decals, and the decals.
const CLUSTERS: usize = 0x9c;
const CLUSTER_SIZE: usize = 0xb0;
const FIRST_DECAL: usize = 0x7c;
const DECAL_COUNT: usize = 0x7e;
const RUNTIME_DECALS: usize = 0xf4;
const RUNTIME_DECAL_SIZE: usize = 0x10;

/// The yaw's and the pitch's radians a step: pi over 127 and over 254.
const YAW: f32 = f32::from_bits(0x3cca_a525);
const PITCH: f32 = f32::from_bits(0x3c4a_a525);
/// How far behind its position a scenario decal's segment starts, and how
/// long it is (`0x17e670`).
const BACK_OFF: f32 = 0.01;
/// What the scenario route's draws are seeded with, over the position.
const SEED: u32 = 0xdead_c0de;
/// The float state a game thread runs under.
const MXCSR: u32 = 0x1f80;
const X87_CONTROL: u16 = 0x027f;
/// How far outside its edges a surface is still hit, so a segment through a
/// seam meets one of the two beside it.
const SEAM: f32 = 1e-4;
/// The most vertex bytes the decals of one structure take.
const VERTEX_BYTES: usize = 16 << 20;

fn text(e: impl Display) -> String {
    e.to_string()
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `at + by * v`.
fn along(at: [f32; 3], v: [f32; 3], by: f32) -> [f32; 3] {
    std::array::from_fn(|i| at[i] + by * v[i])
}

fn bits<const N: usize>(v: [f32; N]) -> [u32; N] {
    v.map(f32::to_bits)
}

/// Which way a placement of this yaw and pitch is thrown.
fn direction(yaw: i8, pitch: i8) -> [f32; 3] {
    let (yaw, pitch) = (f32::from(yaw) * YAW, f32::from(pitch) * PITCH);
    let level = pitch.cos();
    [level * yaw.cos(), level * yaw.sin(), pitch.sin()]
}

type Bounds = ([f32; 3], [f32; 3]);

fn bounds_of(points: impl IntoIterator<Item = [f32; 3]>) -> Option<Bounds> {
    points.into_iter().fold(None, |bounds, p| {
        let (low, high) = bounds.unwrap_or((p, p));
        Some((
            std::array::from_fn(|i| low[i].min(p[i])),
            std::array::from_fn(|i| high[i].max(p[i])),
        ))
    })
}

/// Where a segment meets a surface.
#[derive(Clone, Copy, Debug)]
struct Hit {
    /// The part of the segment before it.
    at: f32,
    surface: u32,
    /// The surface's plane, facing as the surface does.
    plane: [f32; 4],
}

/// A collision BSP and the box around each of its surfaces.
struct Solid {
    bsp: Bsp,
    rings: Vec<Vec<usize>>,
    surfaces: Vec<Option<Bounds>>,
    whole: Option<Bounds>,
}

impl Solid {
    fn new(bsp: Bsp) -> Self {
        let rings: Vec<Vec<usize>> = (0..bsp.surfaces.len())
            .map(|surface| bsp.surface_ring(surface))
            .collect();
        let point = |v: &usize| bsp.vertices.get(*v).map(|v| v.point);
        let surfaces = rings
            .iter()
            .map(|ring| bounds_of(ring.iter().filter_map(point)))
            .collect();
        let whole = bounds_of(bsp.vertices.iter().map(|v| v.point));
        Self {
            bsp,
            rings,
            surfaces,
            whole,
        }
    }

    /// The first surface the segment from `start` over `delta` meets that
    /// faces it, or that has two sides.
    fn hit(&self, start: [f32; 3], delta: [f32; 3]) -> Option<Hit> {
        let end = along(start, delta, 1.0);
        let mut nearest: Option<Hit> = None;
        for (index, surface) in self.bsp.surfaces.iter().enumerate() {
            let Some((low, high)) = self.surfaces[index] else {
                continue;
            };
            let apart = |i: usize| {
                start[i].max(end[i]) < low[i] - SEAM || start[i].min(end[i]) > high[i] + SEAM
            };
            if (0..3).any(apart) {
                continue;
            }
            let Some(plane) = self.bsp.planes.get(usize::from(surface.plane & 0x7fff)) else {
                continue;
            };
            let plane = if surface.plane & 0x8000 == 0 {
                plane.0
            } else {
                plane.0.map(|x| -x)
            };
            let normal = [plane[0], plane[1], plane[2]];
            let facing = dot(normal, delta);
            let two_sided = surface.flags & 1 != 0;
            if facing == 0.0 || (facing > 0.0 && !two_sided) {
                continue;
            }
            let at = (plane[3] - dot(normal, start)) / facing;
            if !(0.0..=1.0).contains(&at) || nearest.is_some_and(|hit| hit.at <= at) {
                continue;
            }
            if self.is_inside(index, normal, along(start, delta, at)) {
                nearest = Some(Hit {
                    at,
                    surface: index as u32,
                    plane,
                });
            }
        }
        nearest
    }

    /// Whether `p`, on the surface's plane, is within its convex ring.
    fn is_inside(&self, surface: usize, normal: [f32; 3], p: [f32; 3]) -> bool {
        let ring = &self.rings[surface];
        let point = |i: usize| self.bsp.vertices.get(ring[i % ring.len()]).map(|v| v.point);
        let (mut left, mut right) = (false, false);
        for i in 0..ring.len() {
            let (Some(a), Some(b)) = (point(i), point(i + 1)) else {
                return false;
            };
            let edge = sub(b, a);
            let side = dot(cross(edge, sub(p, a)), normal);
            let seam = SEAM * dot(edge, edge).sqrt();
            left |= side > seam;
            right |= side < -seam;
        }
        ring.len() > 2 && !(left && right)
    }
}

/// A placement of an instanced geometry definition's collision.
struct Instance {
    solid: usize,
    placement: InstancedGeometryInstance,
    centre: [f32; 3],
    radius: f32,
}

impl Instance {
    fn new(placement: InstancedGeometryInstance, solid: &Solid) -> Option<Self> {
        let (low, high) = solid.whole?;
        let middle = std::array::from_fn(|i| 0.5 * (low[i] + high[i]));
        let half = sub(high, middle);
        Some(Self {
            solid: usize::try_from(placement.definition).ok()?,
            centre: placement.transform(middle),
            radius: placement.scale.abs() * dot(half, half).sqrt(),
            placement,
        })
    }

    /// Whether the segment comes near enough to look closer.
    fn is_near(&self, start: [f32; 3], delta: [f32; 3]) -> bool {
        let to = sub(self.centre, start);
        let length = dot(delta, delta);
        let nearest = if length > 0.0 {
            (dot(to, delta) / length).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let off = sub(to, along([0.0; 3], delta, nearest));
        let reach = self.radius + SEAM;
        dot(off, off) <= reach * reach
    }

    /// A direction in the definition's space, its length kept.
    fn turned(&self, v: [f32; 3]) -> [f32; 3] {
        self.placement.basis.map(|axis| dot(axis, v))
    }

    fn matrix(&self) -> Basis {
        let [forward, left, up] = self.placement.basis.map(bits);
        Basis {
            scale: self.placement.scale.to_bits(),
            forward,
            left,
            up,
            position: bits(self.placement.position),
        }
    }
}

/// Where a shot lands: in the structure's own space, or in that of the
/// instanced geometry it hit.
struct Landing<'a> {
    solid: &'a Solid,
    matrix: Option<Basis>,
    direction: [f32; 3],
    placement: Placement,
    /// The hit in the level's space.
    hit: [f32; 3],
}

/// What a structure's decals land on.
#[derive(Default)]
struct Level {
    structure: Option<Solid>,
    /// By instanced geometry definition; none where it has no collision.
    solids: Vec<Option<Solid>>,
    instances: Vec<Instance>,
}

impl Level {
    /// Reads the collision of the structure whose payload is `bytes`, read
    /// at `address`, and of its instanced geometry.
    fn read(bytes: &[u8], address: u32) -> Result<Self, String> {
        let view = TagView::new(bytes, address);
        let own = view
            .block(view.bytes(), SBSP_COLLISION_FIELD, Bsp::STRUCTURE_SIZE)
            .map_err(text)?;
        let structure = match own.first() {
            Some(element) => {
                let at = element.as_ptr() as usize - bytes.as_ptr() as usize;
                let bsp = Bsp::decode_structure(bytes, address, at).map_err(text)?;
                Some(Solid::new(bsp))
            }
            None => None,
        };
        let definitions = instance_definitions(&view).map_err(text)?;
        let placements =
            InstancedGeometryInstance::placements(&view, definitions.len()).map_err(text)?;
        let placed: HashSet<i16> = placements.iter().map(|p| p.definition).collect();
        let solids = definitions
            .iter()
            .enumerate()
            .map(|(index, element)| {
                if !i16::try_from(index).is_ok_and(|index| placed.contains(&index)) {
                    return Ok(None);
                }
                // A view's reads are budgeted, and definitions share theirs.
                let own = TagView::new(bytes, address);
                let bsp = InstancedGeometryDefinition::collision(&own, element).map_err(text)?;
                Ok((!bsp.surfaces.is_empty()).then(|| Solid::new(bsp)))
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Self::new(structure, solids, placements))
    }

    fn new(
        structure: Option<Solid>,
        solids: Vec<Option<Solid>>,
        placements: Vec<InstancedGeometryInstance>,
    ) -> Self {
        let instances = placements
            .into_iter()
            .filter_map(|placement| {
                let definition = usize::try_from(placement.definition).ok()?;
                Instance::new(placement, solids.get(definition)?.as_ref()?)
            })
            .collect();
        Self {
            structure,
            solids,
            instances,
        }
    }

    /// Where `shot` lands, if a surface is there. The structure is taken
    /// before an instance no nearer than it.
    fn land(&self, shot: &Shot) -> Option<Landing<'_>> {
        let start = along(shot.position, shot.direction, -BACK_OFF);
        let delta = shot.direction;
        let own = self.structure.as_ref();
        let mut best = own.and_then(|solid| Some((solid.hit(start, delta)?, solid, None)));
        for instance in &self.instances {
            let Some(solid) = self.solids[instance.solid].as_ref() else {
                continue;
            };
            let scale = instance.placement.scale;
            if scale == 0.0 || !instance.is_near(start, delta) {
                continue;
            }
            let within = |v| instance.turned(v).map(|x| x / scale);
            let from = within(sub(start, instance.placement.position));
            let Some(hit) = solid.hit(from, within(delta)) else {
                continue;
            };
            if best
                .as_ref()
                .is_none_or(|(nearest, ..)| hit.at < nearest.at)
            {
                best = Some((hit, solid, Some((instance, from, within(delta)))));
            }
        }
        let (hit, solid, instance) = best?;
        let world = along(start, delta, hit.at);
        let (matrix, position, direction) = match instance {
            Some((instance, from, within)) => (
                Some(instance.matrix()),
                along(from, within, hit.at),
                instance.turned(shot.direction),
            ),
            None => (None, world, shot.direction),
        };
        Some(Landing {
            solid,
            matrix,
            direction,
            placement: Placement {
                position: bits(position),
                cluster: ClusterId::new(u32::from(shot.cluster)),
                plane: bits(hit.plane),
                surface: SurfaceId::new(hit.surface),
            },
            hit: world,
        })
    }
}

/// The `deca` tags and bitmaps the builder reads, by datum.
#[derive(Default)]
struct Tags {
    decals: HashMap<u32, DecalTag>,
    bitmaps: HashMap<u32, Bitmap>,
}

impl Tags {
    /// The tags `first` names, each with its chain and their bitmaps. One
    /// that does not read is not among them.
    fn read(
        map: &NativeMap,
        library: &ShaderLibrary,
        first: impl IntoIterator<Item = u32>,
    ) -> Self {
        let mut tags = Self::default();
        for mut datum in first {
            while datum != NONE && !tags.decals.contains_key(&datum) {
                let Some(tag) = read_decal(map, library, datum) else {
                    break;
                };
                tags.decals.insert(datum, tag);
                if let Some(bitmap) = read_bitmap(map, library, tag.bitmap) {
                    tags.bitmaps.insert(tag.bitmap, bitmap);
                }
                datum = tag.next;
            }
        }
        tags
    }
}

/// The words at `address`.
fn words<const N: usize>(library: &ShaderLibrary, address: u32) -> Option<[u32; N]> {
    let mut out = [0; N];
    for (i, out) in out.iter_mut().enumerate() {
        *out = word(library, address.wrapping_add(4 * i as u32))?;
    }
    Some(out)
}

/// The two half words at `address`, the lower first.
fn halves(library: &ShaderLibrary, address: u32) -> Option<[u16; 2]> {
    let word = word(library, address)?;
    Some([word as u16, (word >> 16) as u16])
}

/// The elements of the block at `address`, `size` bytes each, as `read`
/// makes them.
fn block<T>(
    library: &ShaderLibrary,
    address: u32,
    size: u32,
    read: impl Fn(u32) -> Option<T>,
) -> Option<Vec<T>> {
    let [count, first] = words(library, address)?;
    (0..i32::max(count as i32, 0) as u32)
        .map(|i| read(first.wrapping_add(i * size)))
        .collect()
}

/// The fields of a `deca` tag the builder reads (`sim_effects::decal_build::DecalTag`).
fn read_decal(map: &NativeMap, library: &ShaderLibrary, datum: u32) -> Option<DecalTag> {
    let at = tag_address(map, datum)?;
    let [flags, kind] = halves(library, at)?;
    let [layer, max_overlapping] = halves(library, at + 4)?;
    Some(DecalTag {
        flags,
        kind,
        layer,
        max_overlapping,
        next: word(library, at + 0xc)?,
        radius: words(library, at + 0x10)?,
        overlap_scale: word(library, at + 0x18)?,
        colour: [words(library, at + 0x1c)?, words(library, at + 0x28)?],
        lifetime: words(library, at + 0x34)?,
        decay: words(library, at + 0x3c)?,
        bitmap: word(library, at + 0x8c)?,
        maximum_sprite_extent: word(library, at + 0xa4)?,
    })
}

/// The fields of a `bitm` tag the builder reads (`sim_effects::decal_build::Bitmap`).
fn read_bitmap(map: &NativeMap, library: &ShaderLibrary, datum: u32) -> Option<Bitmap> {
    let at = tag_address(map, datum)?;
    let sprite = |at| {
        Some(Sprite {
            image: halves(library, at)?[0] as i16,
            rect: words(library, at + 8)?,
            registration: words(library, at + 0x18)?,
        })
    };
    let sequence = |at| {
        Some(Sequence {
            sprites: block(library, at + 0x34, 0x20, sprite)?,
        })
    };
    let image = |at| {
        let [width, height] = halves(library, at + 4)?.map(|side| side as i16);
        Some(Image { width, height })
    };
    Some(Bitmap {
        layout: halves(library, at)?[0],
        sequences: block(library, at + 0x3c, 0x3c, sequence)?,
        images: block(library, at + 0x44, 0x74, image)?,
    })
}

/// A collision index, `0xffff` for none.
fn widen(index: u16) -> u32 {
    if index == u16::MAX {
        NONE
    } else {
        u32::from(index)
    }
}

/// What the builder reads round one landing.
struct World<'a> {
    bsp: &'a Bsp,
    tags: &'a Tags,
    words: CallerWords,
}

impl DecalWorld for World<'_> {
    fn surface(&self, surface: SurfaceId) -> Option<SurfaceInfo> {
        let s = self.bsp.surfaces.get(surface.get() as usize)?;
        Some(SurfaceInfo {
            plane: PlaneId::new(u32::from(s.plane & 0x7fff)),
            flipped: s.plane & 0x8000 != 0,
            first_edge: EdgeId::new(widen(s.first_edge)),
            flags: s.flags,
            material: u32::from(s.material),
            cluster: ClusterId::NONE,
        })
    }

    fn edge(&self, edge: EdgeId) -> Option<EdgeInfo> {
        let e = self.bsp.edges.get(edge.get() as usize)?;
        Some(EdgeInfo {
            start: VertexId::new(widen(e.start_vertex)),
            end: VertexId::new(widen(e.end_vertex)),
            forward: EdgeId::new(widen(e.forward_edge)),
            reverse: EdgeId::new(widen(e.reverse_edge)),
            left: SurfaceId::new(widen(e.left_surface)),
            right: SurfaceId::new(widen(e.right_surface)),
        })
    }

    fn vertex(&self, vertex: VertexId) -> Option<[u32; 3]> {
        let v = self.bsp.vertices.get(vertex.get() as usize)?;
        Some(bits(v.point))
    }

    fn plane(&self, plane: PlaneId) -> Option<[u32; 4]> {
        let p = self.bsp.planes.get(plane.get() as usize)?;
        Some(bits(p.0))
    }

    fn edge_count(&self) -> usize {
        self.bsp.edges.len()
    }

    /// None: the decal's own cluster draws it.
    fn flood_clusters(&self, _: ClusterId, _: [u32; 3], _: u32, _: usize, _: &mut Vec<ClusterId>) {}

    fn decal_tag(&self, tag: u32) -> Option<DecalTag> {
        self.tags.decals.get(&tag).copied()
    }

    fn bitmap(&self, tag: u32) -> Option<&Bitmap> {
        self.tags.bitmaps.get(&tag)
    }

    fn image_resident(&self, _: u32, _: i16) -> bool {
        true
    }

    fn time(&self) -> Option<GameTime> {
        Some(GameTime {
            valid: true,
            seconds_per_tick: (1.0f32 / 30.0).to_bits(),
            tick: 0,
        })
    }

    fn caller_words(&self) -> CallerWords {
        self.words
    }
}

impl DecalShade for World<'_> {
    /// Unlit, as the game answers on every path (`0x0d47d0`).
    fn shade(&self, _: &Placement) -> Shade {
        Shade {
            colour: [0; 3],
            lit: false,
        }
    }
}

/// The store's vertex space, given out from its start: nothing the store
/// lets go is used again, as a level's decals stay.
struct Pool {
    starts: Vec<usize>,
    next: usize,
    limits: DecalLimits,
}

impl Allocator for Pool {
    fn allocate(&mut self, bytes: u32) -> u32 {
        let unit = 1usize << self.limits.pool_shift;
        let end = self.next + (bytes as usize).next_multiple_of(unit);
        if end > self.limits.vertex_bytes || self.starts.len() >= self.limits.allocations {
            return NONE;
        }
        self.starts.push(self.next);
        self.next = end;
        self.starts.len() as u32 - 1
    }

    fn vertex_space(&mut self, allocation: u32) -> Option<usize> {
        self.offset(allocation)
    }

    fn offset(&self, allocation: u32) -> Option<usize> {
        self.starts.get(allocation as usize).copied()
    }

    fn release(&mut self, _: u32) {}

    fn allocations(&self) -> Vec<u32> {
        (0..self.starts.len() as u32).collect()
    }

    fn next_stamp(&mut self) {}
}

/// What became of a structure's shots.
#[derive(Debug, Default, PartialEq, Eq)]
struct Tally {
    /// No surface is where these are thrown.
    missed: usize,
    /// The builder's own refusals, but for the overlap rule's.
    refused: HashMap<&'static str, usize>,
    /// Built, and not read back.
    unread: usize,
}

impl Tally {
    fn refuse(&mut self, why: Refusal) {
        let why = match why {
            // The rule the game thins the same decal by.
            Refusal::Overlap => return,
            Refusal::Unresolved => "their tag or its bitmap did not read",
            Refusal::EmptyWorkList => "no surface there takes them",
            Refusal::NoVertexSpace => "no room for their vertices",
            Refusal::NoRecord => "no room for their records",
            Refusal::NoCluster => "they stand in no cluster",
            Refusal::NotResident => "their bitmap is not loaded",
        };
        *self.refused.entry(why).or_default() += 1;
    }

    fn add(&mut self, other: Self) {
        self.missed += other.missed;
        self.unread += other.unread;
        for (why, n) in other.refused {
            *self.refused.entry(why).or_default() += n;
        }
    }

    fn gaps(self) -> Vec<String> {
        let mut gaps: Vec<String> = self
            .refused
            .into_iter()
            .chain([
                ("no surface is there", self.missed),
                ("their vertices did not read back", self.unread),
            ])
            .filter(|&(_, n)| n > 0)
            .map(|(why, n)| format!("{n} are not drawn: {why}"))
            .collect();
        gaps.sort_unstable();
        gaps
    }
}

/// The decals of one structure as they are built.
struct Built {
    decals: Decals,
    pool: Pool,
    limits: DecalLimits,
    soup: WorkList,
    scratch: ClipScratch,
}

impl Built {
    /// Room for `shots` decals and their chains over `clusters`.
    fn new(shots: usize, clusters: usize) -> Self {
        let records = (4 * shots).clamp(DecalLimits::RETAIL.records, 0x1_0000);
        let limits = DecalLimits {
            records,
            allocations: records,
            bucket_clusters: clusters.max(DecalLimits::RETAIL.bucket_clusters),
            vertex_bytes: VERTEX_BYTES,
            ..DecalLimits::RETAIL
        };
        let mut decals = Decals::new(limits);
        decals.reset();
        Self {
            decals,
            pool: Pool {
                starts: Vec::new(),
                next: 0,
                limits,
            },
            limits,
            soup: WorkList::new(&limits),
            scratch: ClipScratch::new(&limits),
        }
    }

    /// `add_chain` (`0x17ee20`): `shot`'s decal and those its tag names
    /// after it, until one is refused.
    fn add(&mut self, tags: &Tags, shot: &Shot, landing: &Landing<'_>) -> Result<(), Refusal> {
        let world = World {
            bsp: &landing.solid.bsp,
            tags,
            words: CallerWords {
                hit: bits(landing.hit),
                site: u32::from(landing.matrix.is_some()),
                // 0 is an entry with no stamp.
                stamp: u32::from(shot.cluster) + 1,
            },
        };
        let [x, y, z] = bits(shot.position);
        let mut rng = DecalRng::new(x ^ y ^ z ^ SEED);
        let mut fpu = Fpu::new(MXCSR, X87_CONTROL);
        let mut cache = DrawCache::default();
        let (placement, matrix) = (&landing.placement, landing.matrix.as_ref());
        let mut link = shot.tag;
        let mut seen = HashSet::new();
        while link != NONE && seen.insert(link) {
            let mut frame = Frame::default();
            let args = SetupArgs {
                tag: link,
                placement,
                matrix,
                direction: bits(landing.direction),
                radius_scale: 1.0f32.to_bits(),
                scenario: true,
                sequence: None,
                skip_overlap: false,
            };
            let decals = &mut self.decals;
            setup(
                &world, decals, &mut rng, &mut fpu, &args, &mut frame, &mut cache,
            )?;
            frame_build_own(&mut fpu, &mut frame);
            let tag = world.decal_tag(link).ok_or(Refusal::Unresolved)?;
            let args = GatherArgs {
                tag: &tag,
                seed: placement.surface,
            };
            let (soup, scratch) = (&mut self.soup, &mut self.scratch);
            gather(
                &world,
                &mut fpu,
                &args,
                &mut frame,
                soup,
                scratch,
                &self.limits,
            );
            let args = EmitArgs {
                tag: link,
                placement,
                matrix,
                forced: true,
            };
            let pool = &mut self.pool;
            link = emit(
                &world, decals, pool, &mut rng, &mut fpu, &args, &frame, soup, &mut cache,
            )?;
        }
        Ok(())
    }
}

/// `shots` on `level`, in their order, as a view of `scene`.
fn build_view(
    bsp: usize,
    level: &Level,
    tags: &Tags,
    shots: &[Shot],
    clusters: usize,
    scene: &mut SceneBuilder,
) -> Result<Tally, String> {
    let mut tally = Tally::default();
    let mut built = Built::new(shots.len(), clusters);
    for shot in shots {
        let Some(landing) = level.land(shot) else {
            tally.missed += 1;
            continue;
        };
        if let Err(why) = built.add(tags, shot, &landing) {
            tally.refuse(why);
        }
    }
    let key = ViewKey {
        kind: ViewKind::Game,
        player: 0,
        // A structure with no shots produces no view. Keep the scenario
        // index so that those holes do not renumber the remaining views.
        view: u8::try_from(bsp).map_err(|_| "structure index exceeds the view key")?,
    };
    // The decals are drawn for the frame's own camera.
    let camera = RenderCamera {
        position: [0.0; 3],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        fov: 1.0,
        projection_xy: None,
        viewport: [0, 0, 480, 640],
        near: 0.1,
        far: 100.0,
    };
    let debug = |e| format!("{e:?}");
    scene.open_view(key, camera).map_err(debug)?;
    let clusters: Vec<u16> = (0..clusters).map_while(|c| u16::try_from(c).ok()).collect();
    let source = Source::Store(&built.decals, &built.pool);
    let read = extract_from(source, &clusters, scene).map_err(debug)?;
    tally.unread = read.map_or(0, |read| read.remainder as usize);
    Ok(tally)
}

/// The scenario's decal palette: a `deca` datum an element.
fn palette(map: &mut NativeMap) -> Result<Vec<u32>, String> {
    let scenario = map.scenario().ok_or("the map has no scenario")?.clone();
    let location = scenario.location.ok_or("the scenario has no payload")?;
    let bytes = map.read_tag_bytes(scenario.id).map_err(text)?;
    let view = TagView::new(&bytes, location.address);
    let root = view.at(0, SCENARIO_ROOT).map_err(text)?;
    let elements = view.block(root, PALETTE, PALETTE_SIZE).map_err(text)?;
    Ok(elements
        .iter()
        .map(|e| u32::from_le_bytes([e[4], e[5], e[6], e[7]]))
        .collect())
}

/// The decals of the structure whose payload is `bytes`, cluster by
/// cluster, how many clusters it has, and how many decals name no tag.
fn shots(bytes: &[u8], address: u32, palette: &[u32]) -> Result<(Vec<Shot>, usize, usize), String> {
    let view = TagView::new(bytes, address);
    let clusters = view
        .block(view.bytes(), CLUSTERS, CLUSTER_SIZE)
        .map_err(text)?;
    let decals = view
        .block(view.bytes(), RUNTIME_DECALS, RUNTIME_DECAL_SIZE)
        .map_err(text)?;
    let half = |b: &[u8], at: usize| i16::from_le_bytes([b[at], b[at + 1]]);
    let (mut shots, mut unnamed) = (Vec::new(), 0);
    for (index, cluster) in clusters.iter().enumerate() {
        let Ok(first) = usize::try_from(half(cluster, FIRST_DECAL)) else {
            continue;
        };
        let count = usize::try_from(half(cluster, DECAL_COUNT)).unwrap_or(0);
        for decal in decals.iter().skip(first).take(count) {
            let float = |at: usize| {
                f32::from_le_bytes([decal[at], decal[at + 1], decal[at + 2], decal[at + 3]])
            };
            let tag = palette.get(usize::from(decal[0xc])).copied();
            let Some(tag) = tag.filter(|&tag| tag != NONE) else {
                unnamed += 1;
                continue;
            };
            shots.push(Shot {
                position: [float(0), float(4), float(8)],
                direction: direction(decal[0xe] as i8, decal[0xf] as i8),
                tag,
                cluster: u16::try_from(index).map_err(text)?,
            });
        }
    }
    Ok((shots, clusters.len(), unnamed))
}

/// Reads what [`build`] walks, and makes nothing of it: a walk through a
/// structure whose bytes are not all there may not end.
pub fn touch(map: &mut NativeMap, library: &ShaderLibrary) -> Result<(), String> {
    let palette = palette(map)?;
    Tags::read(map, library, palette);
    for (bsp, _) in native_render::load::scenario_bsps(map).map_err(text)? {
        tags::decal_rows::read_structure(map, bsp).map_err(text)?;
    }
    Ok(())
}

/// Builds the decals every structure of `map` places. A structure that does
/// not read is a gap, and so is each kind of decal that is not built.
pub fn build(map: &mut NativeMap, library: &ShaderLibrary) -> Result<Placed, String> {
    let palette = palette(map)?;
    let tags = Tags::read(map, library, palette.iter().copied());
    let bsps = native_render::load::scenario_bsps(map).map_err(text)?;
    let mut scene = SceneBuilder::default();
    scene.begin(SceneId::default());
    let (mut gaps, mut tally, mut unnamed) = (Vec::new(), Tally::default(), 0);
    // Structures overlap where one leads to the next, and both hold what
    // stands there.
    let mut taken = HashSet::new();
    for (index, (bsp, _)) in bsps.into_iter().enumerate() {
        let mut structure = || {
            let address = map.tag(bsp).map_err(text)?.location;
            let address = address.ok_or("it has no payload")?.address;
            // With the rows an editor's save moved out of the structure.
            let bytes = tags::decal_rows::read_structure(map, bsp).map_err(text)?;
            let (mut shots, clusters, without) = shots(&bytes, address, &palette)?;
            unnamed += without;
            shots
                .retain(|shot| taken.insert((bits(shot.position), bits(shot.direction), shot.tag)));
            if shots.is_empty() {
                return Ok(());
            }
            let level = Level::read(&bytes, address)?;
            tally.add(build_view(index, &level, &tags, &shots, clusters, &mut scene)?);
            Ok::<_, String>(())
        };
        if let Err(why) = structure() {
            gaps.push(format!("BSP {index}: {why}"));
        }
    }
    if unnamed > 0 {
        gaps.push(format!("{unnamed} name no tag"));
    }
    gaps.extend(tally.gaps());
    let scene = scene.seal(Stamp::default()).ok_or("no scene was built")?;
    Ok(Placed { scene, gaps })
}

#[cfg(test)]
mod tests;
