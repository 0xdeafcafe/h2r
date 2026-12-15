//! The decal builder over Rust state (docs/engine/wide-geometry.md,
//! "Decals"; the behaviour it keeps is docs/engine/sim-effects/decal-builder-port.md,
//! "The 18 functions").
//!
//! Retail builds a decal in the island under `0x17ee20`: setup
//! (`0x17ef10`), gather and clip (`0x17fd20`, `0x17dd80`), emit
//! (`0x180d80`), once per link of the tag's `next_decal` chain. Here each
//! step is a function over plain data: the level through [`DecalWorld`], the
//! records and vertices in [`crate::decals::Decals`], the stream word in
//! [`DecalRng`], the float state in [`Fpu`]. Nothing reads guest memory.
//!
//! | Type | Holds | Retail |
//! |---|---|---|
//! | [`DecalWorld`] | what the builder reads of the level, the tags, the clock | the BSP, the tag table, `[0x510c54]`, three caller words |
//! | [`DecalRng`] | the stream word, drawn in retail's order | `[0x4e7408]+4` |
//! | [`Fpu`] | the SSE and x87 state the arithmetic runs under | MXCSR, the x87 control word |
//! | [`DrawCache`] | the first link's draws, reused by later links | `add_chain`'s 28 bytes |
//! | [`Frame`] | the projection one link builds | `add_chain`'s `0x110` bytes |
//! | [`WorkList`] | the clipped polygons | `add_chain`'s `0x5804`-byte soup |
//! | [`ClipScratch`] | the clip's ping-pong buffers | `0x55ec10`, two of `0x60` bytes |
//!
//! - [`setup`]: `0x17ef10`, the overlap gate and the history's slot, the
//!   basis, the angle, sequence and radius draws, the sprite rectangle and
//!   the residency refusal; with `sprite_rect` `0x17cb00`, `basis_from_plane`
//!   `0x142390` and `VECTOR_PERPENDICULAR` `0x11d000`, which only setup calls.
//! - [`frame`]: `frame_build` `0x17d9a0` (setup's last step), `plane_point`
//!   `0x120790`, `surface_plane_reach` `0x17d900`, and the absorbed leaves
//!   `0x120850` (dominant axis) and `0x11cf50` (angle).
//! - [`clip`]: `clip_surface` `0x17dd80`, `clip_polygon` `0x23a6f0`, the
//!   segment-sphere test `0x11e5e0`, the kind table `0x444a38`.
//! - [`gather`]: `0x17fd20`, the flood over the seed's neighbours and the
//!   bend round a shared edge.
//! - [`emit`]: `0x180d80`, the allocation, the root record, the shade, the
//!   packed vertices (`pack_vertex_word` `0x180c60`), the record's fill and
//!   colour (`0x131c20`, `0x1318d0`, `0x131a00`, `0x131ed0`, absorbed), the
//!   quad fan, the object matrix and the spread.
//!
//! Floats follow decal-builder-port.md "Float rules": SSE sequences on
//! [`sim_core::det::Fp`] in instruction order, x87 ones on
//! [`sim_core::det::X87`], compares read as the branch after them reads
//! them ([`above`], [`below`], [`equal`]).

use std::cmp::Ordering;

pub use level_geo::{ClusterId, EdgeId, PlaneId, SurfaceId, VertexId};
use sim_core::det::{Fp, St, X87};

use crate::decals::DecalLimits;
use crate::random;

pub mod clip;
pub mod emit;
pub mod frame;
pub mod gather;
pub mod setup;

#[cfg(test)]
mod geometry_tests;
#[cfg(test)]
pub(crate) mod tests;

/// The image's floats the builder reads, by name, each with the address
/// retail reads it from.
pub mod tuning {
    /// `1.0`, `[0x45dbc0]`.
    pub const UNIT: u32 = 0x3f80_0000;
    /// `-1.0`, `[0x45dbcc]`.
    pub const NEG_UNIT: u32 = 0xbf80_0000;
    /// `0.0`, `[0x45dbd8]`.
    pub const ZERO: u32 = 0;
    /// `1e-4`, `[0x45dbdc]`: below it a length is degenerate.
    pub const CLOSE: u32 = 0x38d1_b717;
    /// `-1e-4`, `[0x45ddfc]`: the direction must be this far into the
    /// surface for a decal flagged [`super::flags::NO_RANDOM_ROTATION`] to
    /// align to it.
    pub const FACING: u32 = 0xb8d1_b717;
    /// `f32::MAX`, `[0x44aed4]`.
    pub const FAR: u32 = 0x7f7f_ffff;
    /// The draw scale, `[0x45dc50]` (just above `2^-16`).
    pub const DRAW_SCALE: u32 = 0x3780_0080;
    /// `2 pi`, `[0x43f17c]`: the angle draw.
    pub const TWO_PI: u32 = 0x40c9_0fdb;
    /// `256.0`, `[0x45dd5c]`: a fade's opacity scale.
    pub const OPACITY_SCALE: u32 = 0x4380_0000;
    /// `255.0`, `[0x45dc38]`: a fade's opacity limit.
    pub const OPACITY_LIMIT: u32 = 0x437f_0000;
    /// The eight in-plane directions a decal snapped to an axis picks
    /// among, `(x, y)`: `i16` tables at `0x468cac` and `0x468cc0`.
    pub const COMPASS: [(i16, i16); 8] = [(1, 1), (1, -1), (-1, -1), (-1, 1), (0, 1), (1, 0), (0, -1), (-1, 0)];
    /// The pick's first best: retail starts it at entry 4, not at none.
    pub const COMPASS_START: usize = 4;
}

/// Bits of a `deca` tag's flags word (`+0`), named as the tag
/// definition's bits are in Halo 1's `deca`, whose `+0` holds the same bits
/// (docs/formats/tags/effects.md).
pub mod flags {
    /// The decal turns to the caller's direction instead of drawing an
    /// angle (`0x17f322`).
    pub const NO_RANDOM_ROTATION: u16 = 0x8;
    /// With [`NO_RANDOM_ROTATION`], the turn snaps to one of
    /// [`super::tuning::COMPASS`] in the surface's own basis (`0x17f379`).
    pub const SNAP_TO_AXIS: u16 = 0x20;
    /// The extents keep the image's (or the sprite's) aspect (`0x17fb96`,
    /// `0x17cb8e`).
    pub const PRESERVE_ASPECT: u16 = 0x100;
}

/// `ja` after a compare: ordered and greater.
pub fn above(o: Option<Ordering>) -> bool {
    o == Some(Ordering::Greater)
}

/// `jb` after a compare: less, or unordered (CF set).
pub fn below(o: Option<Ordering>) -> bool {
    matches!(o, Some(Ordering::Less) | None)
}

/// `ucomiss`, `lahf`, `test ah,0x44`, then `jnp`: ordered and equal.
pub fn equal(o: Option<Ordering>) -> bool {
    o == Some(Ordering::Equal)
}

/// The float state retail's arithmetic runs under: SSE under the entry's
/// MXCSR, x87 under the entry's control word. Both gather the flags the
/// instructions raise; the caller writes them back.
#[derive(Clone, Debug)]
pub struct Fpu {
    pub sse: Fp,
    pub x87: X87,
}

impl Fpu {
    pub fn new(mxcsr: u32, control: u16) -> Self {
        Self { sse: Fp::for_guest(mxcsr), x87: X87::new(control) }
    }

    /// `cvtsi2ss`: rounded to nearest, PE when inexact.
    pub fn cvtsi2ss(&mut self, v: i32) -> u32 {
        let r = v as f32;
        if f64::from(r) != f64::from(v) {
            self.sse.raise(simd::PE);
        }
        r.to_bits()
    }

    /// `fld m32` then `_ftol2` (`0x322b0c`): toward zero, for a value the
    /// caller has held to the byte range. The `fistp` inside raises PE when
    /// the value is not whole; a NaN gives 0, as the helper's indefinite
    /// leaves its low word.
    pub fn ftol(&mut self, v: u32) -> i32 {
        let st = self.x87.load32(v);
        let _ = self.x87.fist32(st);
        let f = f32::from_bits(v);
        if f.is_nan() { 0 } else { f.trunc() as i32 }
    }
}

/// The shared stream's word `[0x4e7408]+4` that the decal draws step, in
/// retail's order (docs/engine/wide-geometry.md, "Decals": setup's angle,
/// sequence and radius; the keep draw and any trim draws; lifetime, decay
/// and colour). `DECAL_CREATE` seeds and restores it around the scenario
/// route; that stays the caller's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecalRng {
    seed: u32,
}

impl DecalRng {
    pub const fn new(seed: u32) -> Self {
        Self { seed }
    }

    /// The word as it stands, to write back.
    pub const fn seed(&self) -> u32 {
        self.seed
    }

    /// One step: `seed = seed * 0x19660d + 0x3c6ef35f`, stored, and its top
    /// half (`shr 16`, 0 to `0xffff`).
    pub fn next_word(&mut self) -> u32 {
        self.seed = random::next(self.seed);
        self.seed >> 16
    }

    /// One step as the x87 draw: `fild` of the top half, `fmul
    /// [0x45dc50]`. The word is never negative, so retail's `fadd
    /// [0x45dbb8]` for a negative one never runs.
    pub fn unit(&mut self, x87: &X87) -> St {
        let w = self.next_word();
        x87.mul(x87.int(i64::from(w)), x87.load32(tuning::DRAW_SCALE))
    }
}

/// A scale and a 4x3 matrix, 13 dwords: the object matrix a decal on an
/// instance is placed by, `basis_from_plane`'s result and the frame's two
/// bases.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Basis {
    /// `+0`.
    pub scale: u32,
    /// `+4`.
    pub forward: [u32; 3],
    /// `+0x10`.
    pub left: [u32; 3],
    /// `+0x1c`.
    pub up: [u32; 3],
    /// `+0x28`.
    pub position: [u32; 3],
}

/// Where `DECAL_CREATE` puts the decal: its frame's record, `ebx` at the
/// entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    /// `+8`.
    pub position: [u32; 3],
    /// `+0x20`; none (`0xffff`) refuses.
    pub cluster: ClusterId,
    /// `+0x28`: the hit surface's plane, normal then `d`.
    pub plane: [u32; 4],
    /// `+0x50`: the surface gather starts from. On a wide map it is
    /// `WideHit`'s.
    pub surface: SurfaceId,
}

/// The `deca` fields the builder reads (crates/formats/tag-defs-data/defs/deca.txt).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DecalTag {
    /// `+0`, [`flags`].
    pub flags: u16,
    /// `+2`, the type (scratch, splatter, burn, painted sign): the row of
    /// [`clip::KINDS`] gather and the clip read.
    pub kind: u16,
    /// `+4`: the record's mode, the bucket row it is linked in and the
    /// render layer.
    pub layer: u16,
    /// `+6`: hits in the overlap history that refuse; 0 skips the gate.
    pub max_overlapping: u16,
    /// `+0xc`: the next tag of the chain, `u32::MAX` for none.
    pub next: u32,
    /// `+0x10`: the radius bounds.
    pub radius: [u32; 2],
    /// `+0x18`: the overlap test's radius scale; 0 is 1.
    pub overlap_scale: u32,
    /// `+0x1c`, `+0x28`: the colour bounds.
    pub colour: [[u32; 3]; 2],
    /// `+0x34`: the lifetime bounds; the upper one is the history entry's.
    pub lifetime: [u32; 2],
    /// `+0x3c`: the decay time bounds.
    pub decay: [u32; 2],
    /// `+0x8c`: the bitmap tag.
    pub bitmap: u32,
    /// `+0xa4`.
    pub maximum_sprite_extent: u32,
}

/// `bitm`'s `texture_layout` (`+0`) of a sprite sheet.
pub const LAYOUT_SPRITES: u16 = 3;

/// The `bitm` fields setup reads (crates/formats/tag-defs-data/defs/bitm.txt).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bitmap {
    /// `+0`, [`LAYOUT_SPRITES`] or another.
    pub layout: u16,
    /// `+0x3c`, `0x3c` bytes each.
    pub sequences: Vec<Sequence>,
    /// `+0x44`, `0x74` bytes each.
    pub images: Vec<Image>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sequence {
    /// `+0x34`, `0x20` bytes each.
    pub sprites: Vec<Sprite>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sprite {
    /// `+0`: the image the sprite is on.
    pub image: i16,
    /// `+8`: left, right, top, bottom.
    pub rect: [u32; 4],
    /// `+0x18`: the registration point, x then y.
    pub registration: [u32; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Image {
    /// `+4`.
    pub width: i16,
    /// `+6`.
    pub height: i16,
}

/// The game time record `[0x510c54]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GameTime {
    /// `+0`: setup reads no time when it is clear.
    pub valid: bool,
    /// `+4`, an `f32`.
    pub seconds_per_tick: u32,
    /// `+8`.
    pub tick: i32,
}

impl GameTime {
    /// `cvtsi2ss` of the tick, `mulss` by the seconds per tick.
    pub fn seconds(&self, fpu: &mut Fpu) -> u32 {
        let t = fpu.cvtsi2ss(self.tick);
        fpu.sse.mul(t, self.seconds_per_tick)
    }
}

/// The three words setup copies into each history entry, read where retail
/// reads them, never derived from the placement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CallerWords {
    /// `0x510c80..0x510c88`: the hit position `DECAL_CREATE` left at its
    /// site 1 or 2.
    pub hit: [u32; 3],
    /// `0x46dd4c`: `DECAL_CREATE`'s site, 0 to 3.
    pub site: u32,
    /// `0x485aa0`: the present counter's low word, the entry's stamp.
    pub stamp: u32,
}

/// A collision surface (retail's 8-byte record).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceInfo {
    /// `+0`'s low 15 bits.
    pub plane: PlaneId,
    /// `+0`'s bit 15: the surface faces against its plane.
    pub flipped: bool,
    /// `+2`.
    pub first_edge: EdgeId,
    /// `+4`.
    pub flags: u8,
    /// `+6`.
    pub material: u32,
    /// The cluster the surface is in, none when the level does not say.
    pub cluster: ClusterId,
}

/// A collision edge (retail's 12-byte record).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EdgeInfo {
    /// `+0`, `+2`.
    pub start: VertexId,
    pub end: VertexId,
    /// `+4`, `+6`.
    pub forward: EdgeId,
    pub reverse: EdgeId,
    /// `+8`, `+0xa`.
    pub left: SurfaceId,
    pub right: SurfaceId,
}

/// What the builder reads of the level, the tags and the clock. A retail
/// map answers from the BSP the call names (the structure's or an instance
/// definition's), a wide one from `LevelGeo`; the builder does not know
/// which. Ids are `level_geo`'s, 32 bits wide.
pub trait DecalWorld {
    /// The surface, `None` past the BSP.
    fn surface(&self, surface: SurfaceId) -> Option<SurfaceInfo>;
    fn edge(&self, edge: EdgeId) -> Option<EdgeInfo>;
    /// A vertex's point, three `f32`s.
    fn vertex(&self, vertex: VertexId) -> Option<[u32; 3]>;
    /// A plane, `(a, b, c, d)` as stored (not flipped).
    fn plane(&self, plane: PlaneId) -> Option<[u32; 4]>;
    /// The BSP's edge count: the bound on a surface's ring.
    fn edge_count(&self) -> usize;
    /// `COLLISION_CLUSTER_FLOOD` (`0x14a5b0`): the clusters a sphere at
    /// `centre` of `radius` reaches from `home`, at most `limit`, in the
    /// flood's order. Its epoch and active byte are the flood's own.
    fn flood_clusters(&self, home: ClusterId, centre: [u32; 3], radius: u32, limit: usize, out: &mut Vec<ClusterId>);

    /// The `deca` tag a datum names.
    fn decal_tag(&self, tag: u32) -> Option<DecalTag>;
    /// The `bitm` tag a datum names.
    fn bitmap(&self, tag: u32) -> Option<&Bitmap>;
    /// Whether an image of a bitmap is resident, or was made so: retail's
    /// stamp test (`+0x70` against `[0x4e6488]`, `+0x50`), then the texture
    /// cache's get (`0x12ccf0`) and request (`0x12ce00`). The bridge answers
    /// it before the call, as a callout that can wait.
    fn image_resident(&self, bitmap: u32, image: i16) -> bool;

    /// `[0x510c54]`, `None` when the pointer is null.
    fn time(&self) -> Option<GameTime>;
    fn caller_words(&self) -> CallerWords;

    /// An edge's two surfaces, left then right.
    fn edge_surfaces(&self, edge: EdgeId) -> Option<[SurfaceId; 2]> {
        self.edge(edge).map(|e| [e.left, e.right])
    }

    /// A surface's vertices round its edge ring, as `surface_plane_reach`
    /// (`0x17d900`) walks it: from the first edge, an edge whose right
    /// surface is this one gives its start vertex and goes on by its
    /// reverse edge, any other its end vertex and its forward edge, until
    /// the first edge comes round. `false` when an id does not resolve or
    /// the ring is longer than the BSP's edges.
    fn surface_vertices(&self, surface: SurfaceId, out: &mut Vec<VertexId>) -> bool {
        out.clear();
        let Some(s) = self.surface(surface) else { return false };
        let mut e = s.first_edge;
        for _ in 0..=self.edge_count() {
            let Some(edge) = self.edge(e) else { return false };
            let right = edge.right == surface;
            out.push(if right { edge.start } else { edge.end });
            e = if right { edge.reverse } else { edge.forward };
            if e == s.first_edge {
                return true;
            }
        }
        false
    }
}

/// The 28 bytes `add_chain` zeroes once a call: the first link's draws,
/// reused by the chain's later links. Emit sets [`DrawCache::drawn`] to its
/// tag's flag bit 0 (`0x181792`), so a link reuses the draws only after a
/// tag that sets it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawCache {
    /// Byte `+0`.
    pub drawn: bool,
    /// `+4`: the radius fraction (setup).
    pub radius: u32,
    /// `+8`: the colour fraction (emit).
    pub colour: u32,
    /// `+0xc`: the lifetime fraction (emit).
    pub lifetime: u32,
    /// `+0x10`: the decay fraction (emit).
    pub decay: u32,
    /// `+0x14`: the angle (setup).
    pub angle: u32,
    /// `+0x18`: the sequence (setup).
    pub sequence: i32,
}

/// The `0x110` bytes `add_chain` zeroes for each link, as named fields.
/// `frame_build` (`0x17d9a0`) writes the first `0x8c` from `basis_in` and
/// `extents_in`; setup writes the rest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    /// `0x00`, `frame_build`: a copy of [`Frame::basis_in`].
    pub basis: Basis,
    /// `0x34`, `frame_build`: a copy of [`Frame::extents_in`].
    pub extents: [u32; 4],
    /// `0x44`, `frame_build`: the projection plane `(a, b, c, d)`.
    pub plane: [u32; 4],
    /// `0x54`, `frame_build`: the plane's dominant axis and its sign.
    pub axis: u16,
    pub sign: u8,
    /// `0x58`, `frame_build`: the four corners in 2D.
    pub corners: [[u32; 2]; 4],
    /// `0x78`, `0x80`, `frame_build`: corners 1 and 3 minus corner 0.
    pub edge_a: [u32; 2],
    pub edge_b: [u32; 2],
    /// `0x88`, `frame_build`: 0 when an edge is degenerate.
    pub inv_det: u32,
    /// `0x8c..0xa4`: per axis, the least and greatest normal component of
    /// the surfaces the decal covers. Setup seeds both with the placement's
    /// normal; gather widens them; emit takes their middle.
    pub normal_range: [[u32; 2]; 3],
    /// `0xa4`: the drawn radius.
    pub radius: u32,
    /// `0xa8`: what setup passes `frame_build`. Setup writes `forward`,
    /// `left`, `up` and `position`; `scale` stays 0.
    pub basis_in: Basis,
    /// `0xdc`: the sprite's extents, left, right, top, bottom.
    pub extents_in: [u32; 4],
    /// `0xec`: the sprite's texture rectangle, left, right, top, bottom.
    pub rect: [u32; 4],
    /// `0xfc`: the sequence.
    pub sequence: u16,
    /// `0xfe`: the sprite in the sequence; setup always takes 0.
    pub sprite: u16,
    /// `0x100`: the image the sprite is on (the bitmap's image when the
    /// rectangle is the default).
    pub image: i16,
    /// `0x104`: the bitmap tag (retail keeps its data pointer).
    pub bitmap: u32,
    /// `0x108`, `0x10c`: retail's pointers to the sequence and the sprite,
    /// set when `sprite_rect` answered.
    pub sprite_found: bool,
}

/// One vertex of the work list, 20 bytes in retail: a position and the
/// texture coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkVertex {
    pub position: [u32; 3],
    pub u: u32,
    pub v: u32,
}

/// The clipped polygons one link emits, `add_chain`'s soup: the vertices
/// (`+0`, the count at `+0x5000`) and each polygon's vertex count
/// (`+0x5002`, the count at `+0x5802`). Bounded by
/// [`DecalLimits::work_vertices`]; what a full list does is the clip's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkList {
    pub vertices: Vec<WorkVertex>,
    pub polygons: Vec<u16>,
}

impl WorkList {
    pub fn new(limits: &DecalLimits) -> Self {
        Self { vertices: Vec::with_capacity(limits.work_vertices), polygons: Vec::with_capacity(limits.work_vertices) }
    }

    pub fn clear(&mut self) {
        self.vertices.clear();
        self.polygons.clear();
    }

    /// Room for `n` more vertices and one more polygon.
    pub fn fits(&self, n: usize, limits: &DecalLimits) -> bool {
        self.vertices.len() + n <= limits.work_vertices && self.polygons.len() < limits.work_vertices
    }
}

/// The clip's two polygon buffers, which retail keeps at `0x55ec10` and
/// picks by the pass counter's low bit. Each holds at most
/// [`DecalLimits::clip_points`] 2D points. They are not state: each clip
/// writes a buffer before it reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClipScratch {
    pub buffers: [Vec<[u32; 2]>; 2],
}

impl ClipScratch {
    pub fn new(limits: &DecalLimits) -> Self {
        Self { buffers: [Vec::with_capacity(limits.clip_points), Vec::with_capacity(limits.clip_points)] }
    }
}

/// Why a link builds nothing. Each is retail's, and none logs a gap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The placement has no cluster (`add_chain`, `0x17ee65`).
    NoCluster,
    /// The overlap history holds `max_overlapping` hits (`0x17f13d`).
    Overlap,
    /// The bitmap's image is not resident and the cache did not make it so
    /// (`0x17fca2`).
    NotResident,
    /// Gather left no polygon (emit, `0x180da7`).
    EmptyWorkList,
    /// The vertex pool had no room (emit, `0x180f2d`).
    NoVertexSpace,
    /// The record array was full, or the keep trim gave up (emit,
    /// `0x180f63`).
    NoRecord,
    /// The tag or its bitmap does not resolve: retail reads through it
    /// regardless. Logged as a gap where it is met.
    Unresolved,
}
