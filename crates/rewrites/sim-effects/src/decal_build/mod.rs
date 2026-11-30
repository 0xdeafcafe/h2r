//! The decal builder's port (docs/rewrites/sim-effects/decal-builder-port.md): the island under
//! `0x17ee20`, which projects a `deca` tag's sprite quad onto a collision BSP's surfaces and
//! writes the clipped quads into the decal vertex pool.
//!
//! This module holds what every lane builds on:
//!
//! - [`Limits`] and [`Tuning`]: every retail cap and every float constant, by name.
//! - [`Fpu`]: the guest's SSE and x87 state, which every kernel computes on.
//! - [`Frame`] ([`frame`]), [`Soup`], [`DrawCache`], [`Placement`], [`Caller`]: the island's
//!   working data, as the stack frames of `0x17ee20` hold it.
//! - [`DecalWorld`] and [`DecalSink`]: what the builder reads and writes of the guest, so a
//!   test, the bridge and the Rust-owned store of lane L7 are three implementations of one
//!   interface.
//!
//! | File | Members |
//! |---|---|
//! | [`frame`] | `0x17d9a0` `frame_build`, `0x142390` `basis_from_plane`, `0x120790` `plane_point`, the absorbed leaves `0x120850`, `0x11cf50`, `0x030bf0`, and `0x11d000` |
//! | [`clip`] | `0x23a6f0` `clip_polygon`, `0x17d900` `surface_plane_reach` |
//! | [`setup`] | `0x17cb00` `sprite_rect` |
//! | [`emit`] | `0x180c60` `pack_vertex_word`, the absorbed leaf `0x131ed0` |
//! | [`record`] | the record functions' signatures, which lane B fills |
//!
//! Float rules: SSE scalar code runs on [`Fpu::fp`] (`det::Fp::guest`) in instruction order and
//! x87 code on [`Fpu::x87`] (`det::X87`) under the entry's control word, so the flags written
//! back are the guest's. A float is carried as its `u32` bits wherever retail moves it through
//! memory.

pub mod clip;
pub mod emit;
pub mod frame;
pub mod setup;

use sim_core::det::{Fp, X87};

pub use frame::{Basis, Frame};

/// Every retail cap, so a larger lobby or map is a different [`Limits`] and not a different
/// builder (docs/rewrites/sim-rewrite.md §1 Headroom). The caps are behaviour under bar E (a full
/// soup drops polygons), so [`Limits::RETAIL`] is what parity runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Vertices the polygon soup holds (`0x400`, 20 bytes each).
    pub soup_vertices: u32,
    /// Surfaces each of the two work lists of `gather` holds (`0x400`).
    pub work_surfaces: u32,
    /// Points `clip_polygon` writes before it gives up (the caller passes `0xc`).
    pub clip_points: u16,
    /// Clusters `spread_clusters` floods (`0x200`).
    pub flood_clusters: u32,
    /// Entries of the overlap history (24, `0x2c` bytes each at `[0x4ea94c]+0x380c`).
    pub overlap_history: u32,
    /// Kept roots above which `keep_trim` runs (`256`).
    pub kept_high: u32,
    /// Kept roots `keep_trim` trims down to (`128`).
    pub kept_low: u32,
    /// Passes `keep_trim` makes before it gives up (`100`).
    pub trim_passes: u32,
}

impl Limits {
    pub const RETAIL: Limits = Limits {
        soup_vertices: 0x400,
        work_surfaces: 0x400,
        clip_points: 12,
        flood_clusters: 0x200,
        overlap_history: 24,
        kept_high: 256,
        kept_low: 128,
        trim_passes: 100,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::RETAIL
    }
}

/// The float constants the island reads, by name. `RETAIL` holds the image's values; a test
/// (`decal_build_differential.rs`) reads each of [`Tuning::image`]'s addresses and compares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tuning {
    /// `1.0` (`0x45dbc0`).
    pub unit: u32,
    /// `-1.0` (`0x45dbcc`): the low clamp of the pack and of the angle's dot.
    pub neg_unit: u32,
    /// `0.0` (`0x45dbd8`).
    pub zero: u32,
    /// `1e-4` (`0x45dbdc`): the length below which a vector is degenerate.
    pub close: u32,
    /// The largest finite `f32` (`0x44aed4`): `surface_plane_reach`'s start.
    pub far: u32,
    /// `0x37800080` (`0x45dc50`): the draw's scale, about `1 / 65536`.
    pub draw_scale: u32,
    /// `2 pi` (`0x43f17c`): the angle draw's scale.
    pub angle_scale: u32,
    /// `1023.5` (`0x45de2c`): the 11-bit components of the packed vertex word.
    pub pack_uv: u32,
    /// `511.5` (`0x45de28`): its 10-bit component.
    pub pack_shade: u32,
    /// `255.0` (`0x45dc38`): the colour pack.
    pub byte_scale: u32,
    /// `2^32` (`0x45dbb8`): added to an unsigned draw read as signed.
    pub wrap_unsigned: u32,
}

impl Tuning {
    pub const RETAIL: Tuning = Tuning {
        unit: 0x3f80_0000,
        neg_unit: 0xbf80_0000,
        zero: 0,
        close: 0x38d1_b717,
        far: 0x7f7f_ffff,
        draw_scale: 0x3780_0080,
        angle_scale: 0x40c9_0fdb,
        pack_uv: 0x447f_e000,
        pack_shade: 0x43ff_c000,
        byte_scale: 0x437f_0000,
        wrap_unsigned: 0x4f80_0000,
    };

    /// Each constant with its name, the image address retail reads it from and its value.
    pub fn image(&self) -> [(&'static str, u32, u32); 11] {
        [
            ("unit", 0x0045_dbc0, self.unit),
            ("neg_unit", 0x0045_dbcc, self.neg_unit),
            ("zero", 0x0045_dbd8, self.zero),
            ("close", 0x0045_dbdc, self.close),
            ("far", 0x0044_aed4, self.far),
            ("draw_scale", 0x0045_dc50, self.draw_scale),
            ("angle_scale", 0x0043_f17c, self.angle_scale),
            ("pack_uv", 0x0045_de2c, self.pack_uv),
            ("pack_shade", 0x0045_de28, self.pack_shade),
            ("byte_scale", 0x0045_dc38, self.byte_scale),
            ("wrap_unsigned", 0x0045_dbb8, self.wrap_unsigned),
        ]
    }
}

impl Default for Tuning {
    fn default() -> Self {
        Self::RETAIL
    }
}

/// MXCSR the game runs with.
pub const MXCSR: u32 = 0x1f80;
/// The x87 control word the game runs with: 53-bit precision, round to nearest, all masked.
pub const CONTROL: u16 = 0x027f;

/// The guest's floating point state, as the island's instructions would leave it.
///
/// [`Fpu::fp`] runs SSE scalar operations under the entry's MXCSR; [`Fpu::x87`] runs x87
/// sequences under its control word. The hook reads [`Fpu::fp`]'s `mxcsr()` and [`Fpu::x87`]'s
/// `flags()` back into the guest, and refuses the call when [`Fpu::exact`] is false (an
/// unmasked exception retail would have delivered as `#XM`).
#[derive(Clone, Debug)]
pub struct Fpu {
    pub fp: Fp,
    pub x87: X87,
}

impl Fpu {
    /// The state under the guest's own words.
    pub fn guest(mxcsr: u32, control: u16) -> Self {
        Self {
            fp: Fp::guest(mxcsr),
            x87: X87::new(control),
        }
    }

    /// The game's words: [`MXCSR`] and [`CONTROL`].
    pub fn retail() -> Self {
        Self::guest(MXCSR, CONTROL)
    }

    /// Whether every SSE operation so far stayed on a path the guest would have run.
    pub fn exact(&self) -> bool {
        self.fp.exact()
    }

    pub fn add(&mut self, a: u32, b: u32) -> u32 {
        self.fp.add(a, b)
    }
    pub fn sub(&mut self, a: u32, b: u32) -> u32 {
        self.fp.sub(a, b)
    }
    pub fn mul(&mut self, a: u32, b: u32) -> u32 {
        self.fp.mul(a, b)
    }
    pub fn div(&mut self, a: u32, b: u32) -> u32 {
        self.fp.div(a, b)
    }

    /// `comiss a, b` as a flags word's `jcc`s read it: [`Cc`].
    pub fn comiss(&mut self, a: u32, b: u32) -> Cc {
        Cc(self.fp.comiss(a, b))
    }

    /// `ucomiss a, b`.
    pub fn ucomiss(&mut self, a: u32, b: u32) -> Cc {
        Cc(self.fp.ucomiss(a, b))
    }

    /// `fcomip st, st(1)` with `a` in `st(0)` and `b` in `st(1)`, both already loaded: the
    /// order as the jumps read it. Ordered compare, so a quiet NaN raises IE.
    pub fn fcomip(&mut self, a: sim_core::det::St, b: sim_core::det::St) -> Cc {
        Cc(self.x87.compare(a, b, false))
    }
}

/// The flags of a `comiss`, `ucomiss` or `fcomip`, read the way the conditional jumps read
/// them: `None` is unordered (ZF, PF and CF all set, so `jb` and `jbe` are taken and `ja` and
/// `jae` are not).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cc(pub Option<std::cmp::Ordering>);

impl Cc {
    /// `ja`: above (CF and ZF clear).
    pub fn ja(self) -> bool {
        self.0 == Some(std::cmp::Ordering::Greater)
    }
    /// `jae`: above or equal (CF clear).
    pub fn jae(self) -> bool {
        matches!(
            self.0,
            Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)
        )
    }
    /// `jb`: below (CF set).
    pub fn jb(self) -> bool {
        !self.jae()
    }
    /// `jbe`: below or equal (CF or ZF set).
    pub fn jbe(self) -> bool {
        !self.ja()
    }
    /// `je`: equal (ZF set), which an unordered compare also sets.
    pub fn je(self) -> bool {
        matches!(self.0, Some(std::cmp::Ordering::Equal) | None)
    }
}

/// A tag's data in the guest: the address the tag table's `+8` holds. `deca` and `bitm` fields
/// are read at fixed offsets from it through [`DecalWorld::read_u32`] and its siblings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TagData(pub u32);

/// A collision BSP's header in the guest (`+0x2c` surfaces, `+0x34` edges, `+0x3c` vertices).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Bsp(pub u32);

/// A decal record's datum handle (the array at `[0x4ea950]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RecordId(pub u32);

/// `deca` tag field offsets, named as the island reads them (docs/rewrites/sim-effects/decal-builder-port.md).
pub mod deca {
    /// The flags word. Bit 8 is `sprite_rect`'s bitmap aspect correction (`0x17cb8e`).
    pub const FLAGS: u32 = 0x00;
    /// The tag reference `emit` returns: the next decal of the chain.
    pub const NEXT: u32 = 0x0c;
    /// The bitmap's tag reference (`-1` for none).
    pub const BITMAP: u32 = 0x8c;
    /// The largest sprite extent the radius is measured against (`f32`).
    pub const MAX_SPRITE_EXTENT: u32 = 0xa4;
}

/// `bitm` tag field offsets, as `sprite_rect` reads them.
pub mod bitm {
    pub const SEQUENCE_COUNT: u32 = 0x3c;
    pub const SEQUENCES: u32 = 0x40;
    pub const IMAGE_COUNT: u32 = 0x44;
    pub const IMAGES: u32 = 0x48;
    /// One sequence is `0x3c` bytes: its sprites' count at `+0x34` and their base at `+0x38`.
    pub const SEQUENCE_SIZE: u32 = 0x3c;
    pub const SPRITE_COUNT: u32 = 0x34;
    pub const SPRITES: u32 = 0x38;
    /// One sprite is `0x20` bytes.
    pub const SPRITE_SIZE: u32 = 0x20;
    /// One image is `0x74` bytes: its width at `+4` and height at `+6`, both `s16`.
    pub const IMAGE_SIZE: u32 = 0x74;
}

/// One surface of a collision BSP (8 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BspSurface {
    /// The plane index, `s16` sign-extended.
    pub plane: i32,
    /// The first edge of the surface's ring, `u16`.
    pub first_edge: u32,
}

/// One edge of a collision BSP (12 bytes). Indices are `u16` in the guest and `u32` here; the
/// two surfaces are `s16` sign-extended, as retail's `movsx` reads them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BspEdge {
    pub start_vertex: u32,
    pub end_vertex: u32,
    pub forward_edge: u32,
    pub reverse_edge: u32,
    pub left_surface: i32,
    pub right_surface: i32,
}

/// The game clock `[0x510c54]` points at: the tick at `+8`, seconds per tick (`f32` bits) at `+4`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameTime {
    pub tick: u32,
    pub seconds_per_tick: u32,
}

/// What `DECAL_CREATE` and the render loop leave in guest memory for the island to read: read
/// where retail reads them, never derived from the placement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallerWords {
    /// `0x510c80..0x510c88`: the hit position `DECAL_CREATE` wrote at its sites 1 and 2.
    pub hit: [u32; 3],
    /// `0x46dd4c`: the site's number, 0 to 3.
    pub site: u32,
    /// `0x485aa0`: the present counter's low word, each history entry's stamp.
    pub stamp: u32,
}

/// An overlap history entry (`0x2c` bytes at `[0x4ea94c]+0x380c`, 24 of them).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HistoryEntry {
    pub tag: u32,
    pub position: [u32; 3],
    pub radius: u32,
    /// `0x510c80` at the time, copied.
    pub hit: [u32; 3],
    pub site: u32,
    pub expiry: u32,
    pub stamp: u32,
}

/// The two counts at `[0x4ea94c]+0x3804` and `+0x3808`, named from the trim logic (the doc's
/// open question 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CountSlot {
    At3804,
    At3808,
}

/// What the builder reads of the guest: tags, the collision BSP, the clocks, the caller's words
/// and the lightmap shade. The bridge answers over guest memory and `sim-tags` views; a test
/// answers over a fixture.
///
/// Reads never fail: an unmapped address reads as zero, which retail's flat memory would fault
/// on and the bridge reports before the call.
pub trait DecalWorld {
    /// The tag table `[0x4e3b44]`: entry `(reference & 0xffff) << 4`, data at `+8`.
    fn tag_data(&self, reference: u32) -> Option<TagData>;
    /// Guest bytes at `addr`: tag blocks, which tag data points into.
    fn read_u8(&self, addr: u32) -> u8;
    fn read_u16(&self, addr: u32) -> u16;
    fn read_u32(&self, addr: u32) -> u32;

    /// Surface `index` of `bsp`.
    fn bsp_surface(&self, bsp: Bsp, index: u32) -> BspSurface;
    /// Edge `index` of `bsp`.
    fn bsp_edge(&self, bsp: Bsp, index: u32) -> BspEdge;
    /// The position of vertex `index` of `bsp`: `f32` bits.
    fn bsp_vertex(&self, bsp: Bsp, index: u32) -> [u32; 3];
    /// `COLLISION_PLANE_FETCH` (`0x14a300`): plane `plane` of `bsp` as `(a, b, c, d)` bits.
    /// Lane C fixes the arguments against `clip_surface`'s one call site (`0x17ddd4`, which
    /// also pushes `edi`).
    fn plane(&self, bsp: Bsp, plane: i32) -> [u32; 4];
    /// `COLLISION_GEOMETRY_TEST` (`0x11e5e0`): whether the sphere of radius `reach` at
    /// `centre` reaches `surface`. Lane C fixes the arguments against `clip_surface`'s two call
    /// sites (`0x17e087`, `0x17e3ad`).
    fn sphere_reaches(&self, bsp: Bsp, surface: u32, centre: [u32; 3], reach: u32) -> bool;

    /// The game clock.
    fn game_time(&self) -> GameTime;
    /// The three words `DECAL_CREATE` and the render loop leave.
    fn caller_words(&self) -> CallerWords;
    /// The lightmap colour under `point` (`surface_shade`, over the store where every block is
    /// resident): three channels as `f32` bits, each clamped to 0..1.
    fn shade(&self, point: [u32; 3]) -> [u32; 3];
}

/// What the builder writes of the guest: records, buckets, the pool, the history, the counts
/// and the stream word. Everything here stays guest bytes until lane L7 of
/// docs/rewrites/engine/world-teardown.md moves it into a store, which changes this trait's one
/// implementation and not the builder.
pub trait DecalSink {
    /// The stream word `[0x4e7408]+4`, as the entry finds it.
    fn seed(&self) -> u32;
    fn set_seed(&mut self, seed: u32);

    /// The pool allocator `[0x509448]`: `0x13d370` allocates `bytes`, `0x13d830` frees. `None`
    /// on a failed allocation, which refuses the decal.
    fn allocate(&mut self, bytes: u32) -> Option<u32>;
    fn free(&mut self, block: u32);
    /// `DECAL_VERTEX_SPACE` (`0x439d0`): where allocation `allocation` keeps its vertices.
    fn vertex_space(&mut self, allocation: u32) -> Option<u32>;

    /// `datum_new` on the decal array: a fresh record, its salted handle, `None` when the
    /// array is full. `datum_delete` gives it back.
    fn datum_new(&mut self) -> Option<RecordId>;
    fn datum_delete(&mut self, record: RecordId);
    /// A record's 16 dwords (`record_clone` copies them whole). `record_read` and
    /// `record_write` are the whole record; `record_set` one dword at byte `offset`.
    fn record_read(&self, record: RecordId) -> [u32; 16];
    fn record_write(&mut self, record: RecordId, image: &[u32; 16]);
    fn record_set(&mut self, record: RecordId, offset: u32, value: u32);
    /// `DECAL_LINK_BUCKET` (`0x17ce00`): link `record` into the bucket of `(mode, cluster)`.
    fn link_bucket(&mut self, mode: u32, cluster: u32, record: RecordId);

    /// The overlap history's entry `slot` (below [`Limits::overlap_history`]).
    fn history(&self, slot: u32) -> HistoryEntry;
    fn set_history(&mut self, slot: u32, entry: &HistoryEntry);
    /// The counts at `+0x3804` and `+0x3808`.
    fn count(&self, slot: CountSlot) -> u32;
    fn set_count(&mut self, slot: CountSlot, value: u32);
    /// The allocation owner table `0x4c8798` (`0x400` words): allocation `index` is owned by
    /// `record`.
    fn set_owner(&mut self, index: u32, record: RecordId);

    /// `COLLISION_CLUSTER_FLOOD` (`0x14a5b0`): the clusters within `reach` of `centre`,
    /// starting at `cluster`, at most `limit`. The port sets the epoch and the active byte
    /// itself, as retail does. Lane B fixes the arguments against `spread_clusters` (`0x180b60`).
    fn flood_clusters(
        &mut self,
        cluster: u32,
        centre: [u32; 3],
        reach: u32,
        limit: u32,
    ) -> Vec<u32>;

    /// The texture cache's get and request (`0x12ccf0`, `0x12ce00`) for the bitmap image at
    /// `image` (a guest address inside the `bitm`): whether it is resident, asking for it when
    /// not. A world whose answer has to wait resolves it before the call; lane E decides
    /// where.
    fn texture_resident(&mut self, image: u32) -> bool;
    /// `0x131c20`: the tag's two colour bounds (`bounds`, a `deca` offset's address) blended by
    /// `fraction` under `mode`; three channels as `f32` bits. Lane D reads it whole and may
    /// absorb it instead.
    fn colour_interpolate(&mut self, bounds: u32, mode: u32, fraction: u32) -> [u32; 3];
}

/// The seven stack words of `0x17ee20`, read at the four call sites of `DECAL_CREATE` and from
/// their use in `setup` and `emit`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caller {
    /// Stack 0: the collision BSP (the structure's `[0x4e0340]`, or an instance definition's `+0x70`).
    pub bsp: Bsp,
    /// Stack 1: the object matrix (a scale `f32` then a 4x3 matrix: 13 words), or none.
    pub matrix: Option<[u32; 13]>,
    /// Stack 2: the caller's normalised direction, a vec3.
    pub direction: [u32; 3],
    /// Stack 3: a radius scale, `f32` bits; 0 is none.
    pub radius_scale: u32,
    /// Stack 4: 1 for a scenario decal, 0 at sites 3 and 4.
    pub scenario: bool,
    /// Stack 5: a forced sprite word; `0xffff` draws one.
    pub forced_sprite: u32,
    /// Stack 6: skip the overlap gate when not 0 (the slot is then the gate's hit count).
    pub skip_gate: u32,
}

/// The placement `DECAL_CREATE` builds (`ebx`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    /// `+8`: the position.
    pub position: [u32; 3],
    /// `+0x20`: the cluster word; `0xffff` refuses the decal.
    pub cluster: u16,
    /// `+0x28`: the surface normal.
    pub normal: [u32; 3],
    /// `+0x50`: the seed surface of the flood.
    pub surface: u32,
}

/// `add_chain`'s 28-byte draw cache, zeroed once a call: a chain's later links reuse the first
/// link's draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawCache {
    /// Byte 0: the draws have been made.
    pub drawn: bool,
    pub radius: u32,
    pub colour: u32,
    pub lifetime: u32,
    pub decay: u32,
    pub angle: u32,
    pub sprite: u32,
}

/// One vertex of the polygon soup (20 bytes in the guest): a position and a texture
/// coordinate, as `f32` bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SoupVertex {
    pub position: [u32; 3],
    pub u: u32,
    pub v: u32,
}

/// The polygon soup `gather` fills and `emit` reads: vertices, and each polygon's vertex
/// count. A buffer sized by [`Limits::soup_vertices`], not an array length.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Soup {
    pub vertices: Vec<SoupVertex>,
    /// Vertex count of each polygon, in order; they sum to `vertices.len()`.
    pub polygons: Vec<u16>,
}

impl Soup {
    pub fn new(limits: &Limits) -> Self {
        Self {
            vertices: Vec::with_capacity(limits.soup_vertices as usize),
            polygons: Vec::new(),
        }
    }

    /// Whether any polygon is left: `add_chain`'s `al`.
    pub fn is_empty(&self) -> bool {
        self.polygons.is_empty()
    }

    pub fn clear(&mut self) {
        self.vertices.clear();
        self.polygons.clear();
    }
}

/// Everything a lane's function takes, bundled: the world, the sink, the caps and the
/// constants, with the guest's float state. Kernels that need only some of it (the ones in
/// [`frame`] and [`clip`]) take those parts directly.
pub struct Env<'a> {
    pub world: &'a dyn DecalWorld,
    pub sink: &'a mut dyn DecalSink,
    pub limits: &'a Limits,
    pub tuning: &'a Tuning,
    pub fpu: Fpu,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Ordering;

    #[test]
    fn retail_tuning_is_the_images_floats() {
        let t = Tuning::RETAIL;
        assert_eq!(f32::from_bits(t.unit), 1.0);
        assert_eq!(f32::from_bits(t.neg_unit), -1.0);
        assert_eq!(f32::from_bits(t.zero), 0.0);
        assert_eq!(f32::from_bits(t.close), 1e-4);
        assert_eq!(f32::from_bits(t.far), f32::MAX);
        assert_eq!(f32::from_bits(t.angle_scale), std::f32::consts::TAU);
        assert_eq!(f32::from_bits(t.pack_uv), 1023.5);
        assert_eq!(f32::from_bits(t.pack_shade), 511.5);
        assert_eq!(f32::from_bits(t.byte_scale), 255.0);
        assert_eq!(f32::from_bits(t.wrap_unsigned), 4_294_967_296.0);
        // The draw's scale is 2^-16 times (1 + 2^-16): retail's constant, not a round 1/65536.
        assert_eq!(
            f32::from_bits(t.draw_scale),
            2f32.powi(-16) * (1.0 + 2f32.powi(-16))
        );
    }

    #[test]
    fn retail_limits_are_the_caps() {
        let l = Limits::RETAIL;
        assert_eq!(
            (l.soup_vertices, l.work_surfaces, l.clip_points),
            (1024, 1024, 12)
        );
        assert_eq!((l.flood_clusters, l.overlap_history), (512, 24));
        assert_eq!((l.kept_high, l.kept_low, l.trim_passes), (256, 128, 100));
        // The soup's buffer is as big as the limit says.
        assert!(Soup::new(&l).vertices.capacity() >= 1024);
    }

    #[test]
    fn condition_codes_read_as_the_jumps_do() {
        let (gt, eq, lt, un) = (
            Cc(Some(Ordering::Greater)),
            Cc(Some(Ordering::Equal)),
            Cc(Some(Ordering::Less)),
            Cc(None),
        );
        // ja / jae / jb / jbe / je for each of the four outcomes of a comiss.
        assert_eq!(
            [gt.ja(), gt.jae(), gt.jb(), gt.jbe(), gt.je()],
            [true, true, false, false, false]
        );
        assert_eq!(
            [eq.ja(), eq.jae(), eq.jb(), eq.jbe(), eq.je()],
            [false, true, false, true, true]
        );
        assert_eq!(
            [lt.ja(), lt.jae(), lt.jb(), lt.jbe(), lt.je()],
            [false, false, true, true, false]
        );
        // Unordered sets ZF, PF and CF: jb, jbe and je are taken, ja and jae are not.
        assert_eq!(
            [un.ja(), un.jae(), un.jb(), un.jbe(), un.je()],
            [false, false, true, true, true]
        );
    }

    #[test]
    fn the_soup_starts_empty() {
        let mut s = Soup::new(&Limits::RETAIL);
        assert!(s.is_empty());
        s.polygons.push(3);
        assert!(!s.is_empty());
        s.clear();
        assert!(s.is_empty() && s.vertices.is_empty());
    }
}
