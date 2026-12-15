//! Emit over hand-built gather output, each expected value worked from the
//! lifted body (`0x180d80`, `0x180c60`, `0x131c20` and its leaves).
//!
//! The common case: the frame's sprite rectangle is the whole texture
//! (`[0, 1, 0, 1]`), every covered normal is `(0, 0, 1)` so the lift is
//! `(0, 0, 2^-8)` (the spreads are 0, the sum `(0, 0, 2)` normalises to
//! `(0, 0, 1)`, times `[0x45dfa0]` = 1/256), the placement sits at the
//! origin in cluster 0, and the cache holds its draws so the stream steps
//! only for the keep draw.

use std::cell::Cell;

use level_geo::{ClusterId, EdgeId, PlaneId, SurfaceId, VertexId};

use super::*;
use crate::decal_build::tests::{TestWorld, f, fpu, placement, seed_for};
use crate::decal_build::{
    Bitmap, CallerWords, DecalTag, EdgeInfo, GameTime, SurfaceInfo, WorkVertex,
};
use crate::decals::{DecalLimits, Decals};

struct World {
    base: TestWorld,
    shade: Shade,
    shades: Cell<u32>,
    radius: Cell<Option<u32>>,
}

impl World {
    fn new(tag: DecalTag) -> Self {
        let mut base = TestWorld::default();
        base.tag = tag;
        Self { base, shade: Shade { colour: [f(0.25); 3], lit: false }, shades: Cell::new(0), radius: Cell::new(None) }
    }
}

impl DecalWorld for World {
    fn surface(&self, s: SurfaceId) -> Option<SurfaceInfo> {
        self.base.surface(s)
    }
    fn edge(&self, e: EdgeId) -> Option<EdgeInfo> {
        self.base.edge(e)
    }
    fn vertex(&self, v: VertexId) -> Option<[u32; 3]> {
        self.base.vertex(v)
    }
    fn plane(&self, p: PlaneId) -> Option<[u32; 4]> {
        self.base.plane(p)
    }
    fn edge_count(&self) -> usize {
        self.base.edge_count()
    }
    fn flood_clusters(&self, home: ClusterId, centre: [u32; 3], radius: u32, limit: usize, out: &mut Vec<ClusterId>) {
        self.radius.set(Some(radius));
        self.base.flood_clusters(home, centre, radius, limit, out);
    }
    fn decal_tag(&self, tag: u32) -> Option<DecalTag> {
        self.base.decal_tag(tag)
    }
    fn bitmap(&self, tag: u32) -> Option<&Bitmap> {
        self.base.bitmap(tag)
    }
    fn image_resident(&self, bitmap: u32, image: i16) -> bool {
        self.base.image_resident(bitmap, image)
    }
    fn time(&self) -> Option<GameTime> {
        self.base.time()
    }
    fn caller_words(&self) -> CallerWords {
        self.base.caller_words()
    }
}

impl DecalShade for World {
    fn shade(&self, _: &Placement) -> Shade {
        self.shades.set(self.shades.get() + 1);
        self.shade
    }
}

/// A bump allocator over the pool's bytes, 64-byte units.
#[derive(Default)]
struct Pool {
    capacity: usize,
    next: usize,
    /// Allocation `i` is at `starts[i]`.
    starts: Vec<usize>,
    released: Vec<u32>,
    stamped: Vec<u32>,
    no_space: bool,
}

impl Pool {
    fn new(capacity: usize) -> Self {
        Self { capacity, ..Self::default() }
    }
}

impl Allocator for Pool {
    fn allocate(&mut self, bytes: u32) -> u32 {
        let units = (bytes as usize).div_ceil(64) * 64;
        if self.next + units > self.capacity {
            return NONE;
        }
        self.starts.push(self.next);
        self.next += units;
        self.starts.len() as u32 - 1
    }
    fn vertex_space(&mut self, allocation: u32) -> Option<usize> {
        self.stamped.push(allocation);
        if self.no_space { None } else { self.offset(allocation) }
    }
    fn offset(&self, allocation: u32) -> Option<usize> {
        self.starts.get(allocation as usize).copied()
    }
    fn release(&mut self, allocation: u32) {
        self.released.push(allocation);
    }
    fn allocations(&self) -> Vec<u32> {
        (0..self.starts.len() as u32).filter(|a| !self.released.contains(a)).collect()
    }
    fn next_stamp(&mut self) {}
}

fn tag() -> DecalTag {
    DecalTag {
        layer: 2,
        lifetime: [f(2.0), f(4.0)],
        decay: [f(1.0), f(5.0)],
        colour: [[0; 3], [f(1.0), f(0.5), 0]],
        next: 0x1234,
        ..DecalTag::default()
    }
}

fn frame() -> Frame {
    Frame {
        rect: [f(0.0), f(1.0), f(0.0), f(1.0)],
        normal_range: [[f(0.0); 2], [f(0.0); 2], [f(1.0); 2]],
        image: 3,
        ..Frame::default()
    }
}

fn at_origin() -> Placement {
    Placement { position: [0; 3], ..placement() }
}

fn drawn() -> DrawCache {
    DrawCache { drawn: true, lifetime: f(0.5), decay: f(0.25), colour: f(0.5), ..DrawCache::default() }
}

fn wv(x: f32, y: f32, u: f32, v: f32) -> WorkVertex {
    WorkVertex { position: [f(x), f(y), 0], u: f(u), v: f(v) }
}

/// The unit square, one polygon of four.
fn square() -> WorkList {
    WorkList {
        vertices: vec![wv(0.0, 0.0, 0.0, 0.0), wv(1.0, 0.0, 1.0, 0.0), wv(1.0, 1.0, 1.0, 1.0), wv(0.0, 1.0, 0.0, 1.0)],
        polygons: vec![4],
    }
}

fn store() -> Decals {
    let mut d = Decals::new(DecalLimits::RETAIL);
    d.reset();
    d
}

struct Out {
    result: Result<u32, Refusal>,
    cache: DrawCache,
    rng: DecalRng,
}

#[allow(clippy::too_many_arguments)]
fn run(world: &World, d: &mut Decals, pool: &mut Pool, p: &Placement, matrix: Option<&Basis>, work: &WorkList, cache: DrawCache, seed: u32) -> Out {
    let mut rng = DecalRng::new(seed);
    let mut cache = cache;
    let mut fp = fpu();
    let args = EmitArgs { tag: 1, placement: p, matrix, forced: false };
    let result = emit(world, d, pool, &mut rng, &mut fp, &args, &frame(), work, &mut cache);
    Out { result, cache, rng }
}

fn vertex(d: &Decals, at: usize) -> [u32; 4] {
    let b = &d.vertices()[at..at + 16];
    [0, 1, 2, 3].map(|k| u32::from_le_bytes(b[4 * k..4 * k + 4].try_into().unwrap()))
}

/// The lift's z.
const LIFT_Z: f32 = 1.0 / 256.0;
/// The shade lane of a shade of 1: `1.0 * 511.5` floors to 511, in the top
/// ten bits.
const SHADE_ONE: u32 = 0x1ff << 22;

/// One quad: `(4 - 1) / 2` = 1 quad, 64 bytes allocated. The fan is `(v0,
/// v1, v2, v3)` (`j` = 1, and `j + 2` = 3 < 4 gives the fourth). Each
/// vertex's word: u and v through `[0, 1, 0, 1]` are themselves, `1.0 *
/// 1023.5` floors to `0x3ff`, 0 to 0; the shade is 1 (layer 2 asks no
/// shade). The record: lifetime `(4 - 2) * 0.5 + 2` = 3, decay `(5 - 1) *
/// 0.25 + 1` = 2, the colour `(0, 0, 0)` to `(1, 0.5, 0)` at 0.5 (mode 0:
/// per channel) = `(0.5, 0.25, 0)`, times 255 `fistp`'d to nearest even =
/// `(128, 64, 0)`, with the opacity byte: `0xff804000`. The spread's radius
/// is the root of the greatest squared distance, at `(1, 1, 2^-8)`:
/// `(2^-16 + 1) + 1`.
#[test]
fn one_quad() {
    let world = World::new(tag());
    let mut d = store();
    let mut pool = Pool::new(0x14000);
    let p = at_origin();
    let seed = seed_for(0xffff);
    let out = run(&world, &mut d, &mut pool, &p, None, &square(), drawn(), seed);
    assert_eq!(out.result, Ok(0x1234));
    // Only the keep draw stepped the stream.
    let mut one = DecalRng::new(seed);
    one.next_word();
    assert_eq!(out.rng, one);
    assert!(!out.cache.drawn, "the tag's flag bit 0 is clear");
    assert_eq!((pool.starts.clone(), pool.stamped.clone()), (vec![0], vec![0]));
    let h = d.owners()[0];
    let r = *d.record(h);
    assert_eq!(r.root, h);
    assert_eq!((r.allocation, r.cluster, r.mode), (0, ClusterId::new(0), 2));
    assert_eq!((r.position, r.tick, r.image, r.quads, r.bitmap), ([0; 3], 5, 3, 1, 1));
    assert_eq!((r.lifetime, r.decay), (f(3.0), f(2.0)));
    assert_eq!(r.colour, 0xff80_4000);
    let words = [SHADE_ONE, SHADE_ONE | 0x3ff, SHADE_ONE | 0x3ff << 11 | 0x3ff, SHADE_ONE | 0x3ff << 11];
    let xy = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    for (k, ((x, y), w)) in xy.into_iter().zip(words).enumerate() {
        assert_eq!(vertex(&d, 16 * k), [f(x), f(y), f(LIFT_Z), w], "vertex {k}");
    }
    let radius_sq = (LIFT_Z * LIFT_Z + 1.0) + 1.0;
    let radius = (f64::from(radius_sq).sqrt() as f32).to_bits();
    assert_eq!(world.radius.get(), Some(radius));
    assert_eq!(world.shades.get(), 0);
}

/// Polygons of 5, 2 and 3 (10 vertices at x = 0..9): `(5-1)/2 + (2-1)/2 +
/// (3-1)/2` = 2 + 0 + 1 quads. The pentagon fans `(0, 1, 2, 3)` then `(0, 3,
/// 4, 0)` (`j` = 3: `j + 2` = 5 is not below 5, so the fourth is `v0`); the
/// pair draws nothing but moves the base by 2; the triangle is `(7, 8, 9,
/// 7)`.
#[test]
fn polygons_fan_into_quads() {
    let world = World::new(tag());
    let mut d = store();
    let mut pool = Pool::new(0x14000);
    let p = at_origin();
    let work = WorkList { vertices: (0..10).map(|i| wv(i as f32, 0.0, 0.0, 0.0)).collect(), polygons: vec![5, 2, 3] };
    let out = run(&world, &mut d, &mut pool, &p, None, &work, drawn(), seed_for(0xffff));
    assert_eq!(out.result, Ok(0x1234));
    assert_eq!(d.record(d.owners()[0]).quads, 3);
    let xs: Vec<f32> = (0..12).map(|k| f32::from_bits(vertex(&d, 16 * k)[0])).collect();
    assert_eq!(xs, [0.0, 1.0, 2.0, 3.0, 0.0, 3.0, 4.0, 0.0, 7.0, 8.0, 9.0, 7.0]);
    assert_eq!(pool.next, 3 * 64);
}

/// A full work list, 256 squares (1024 vertices, the retail limit), is 256
/// quads: `0x4000` bytes, the whole of this pool, the last vertex at
/// `0x3ff0`. A second link finds no room: no record, no draw, nothing
/// released.
#[test]
fn a_full_work_list_fills_the_allocation_and_the_next_finds_none() {
    let world = World::new(tag());
    let mut d = store();
    let mut pool = Pool::new(0x4000);
    let p = at_origin();
    let mut work = WorkList::new(&DecalLimits::RETAIL);
    for i in 0..256 {
        let x = i as f32;
        work.vertices.extend([wv(x, 0.0, 0.0, 0.0), wv(x, 1.0, 1.0, 0.0), wv(x, 2.0, 1.0, 1.0), wv(x, 3.0, 0.0, 1.0)]);
        work.polygons.push(4);
    }
    assert!(!work.fits(1, &DecalLimits::RETAIL));
    let out = run(&world, &mut d, &mut pool, &p, None, &work, drawn(), seed_for(0xffff));
    assert_eq!(out.result, Ok(0x1234));
    assert_eq!(d.record(d.owners()[0]).quads, 256);
    assert_eq!(pool.next, 0x4000);
    assert_eq!(vertex(&d, 0x3ff0)[..2], [f(255.0), f(3.0)]);
    let active = d.header().active;
    let seed = seed_for(0x1234);
    let out = run(&world, &mut d, &mut pool, &p, None, &square(), drawn(), seed);
    assert_eq!(out.result, Err(Refusal::NoVertexSpace));
    assert_eq!(out.rng.seed(), seed);
    assert_eq!(d.header().active, active);
    assert!(pool.released.is_empty());
}

/// No vertex space after the record: the allocation is released, and its
/// owner callback deletes the record.
#[test]
fn no_vertex_space_releases_the_allocation_and_its_record() {
    let world = World::new(tag());
    let mut d = store();
    let mut pool = Pool { no_space: true, ..Pool::new(0x14000) };
    let p = at_origin();
    let out = run(&world, &mut d, &mut pool, &p, None, &square(), drawn(), seed_for(0xffff));
    assert_eq!(out.result, Err(Refusal::NoVertexSpace));
    assert_eq!(pool.released, [0]);
    assert_eq!(d.header().active, 0);
    assert_eq!(d.owners()[0], NONE);
}

/// The object matrix: scale 2, forward `(0, 1, 0)`, left `(-1, 0, 0)`, up
/// `(0, 0, 1)`, position `(10, 0, 0)`. A vertex `(x, y, z)` is scaled to
/// `(2x, 2y, 2z)`, then `x' = up.x z + y left.x + forward.x x + 10` = `10 -
/// 2y`, `y' = forward.y x + up.y z + left.y y` = `2x`, `z' = 2z`. The words
/// are not moved, and the spread's radius is taken before the move.
#[test]
fn the_object_matrix_moves_each_quad() {
    let world = World::new(tag());
    let mut d = store();
    let mut pool = Pool::new(0x14000);
    let p = at_origin();
    let m = Basis {
        scale: f(2.0),
        forward: [f(0.0), f(1.0), f(0.0)],
        left: [f(-1.0), f(0.0), f(0.0)],
        up: [f(0.0), f(0.0), f(1.0)],
        position: [f(10.0), f(0.0), f(0.0)],
    };
    let out = run(&world, &mut d, &mut pool, &p, Some(&m), &square(), drawn(), seed_for(0xffff));
    assert_eq!(out.result, Ok(0x1234));
    let moved = [(10.0, 0.0), (10.0, 2.0), (8.0, 2.0), (8.0, 0.0)];
    let words = [SHADE_ONE, SHADE_ONE | 0x3ff, SHADE_ONE | 0x3ff << 11 | 0x3ff, SHADE_ONE | 0x3ff << 11];
    for (k, ((x, y), w)) in moved.into_iter().zip(words).enumerate() {
        assert_eq!(vertex(&d, 16 * k), [f(x), f(y), f(2.0 * LIFT_Z), w], "vertex {k}");
    }
    let radius_sq = (LIFT_Z * LIFT_Z + 1.0) + 1.0;
    assert_eq!(world.radius.get(), Some((f64::from(radius_sq).sqrt() as f32).to_bits()));
}

/// The spread: the flood reaches clusters 0 (home), 3 and 5; the root
/// chains a clone in 3, then one in 5, each a copy of the filled root.
#[test]
fn the_root_spreads_to_the_clusters_its_radius_reaches() {
    let mut world = World::new(tag());
    world.base.flood = vec![ClusterId::new(0), ClusterId::new(3), ClusterId::new(5)];
    let mut d = store();
    let mut pool = Pool::new(0x14000);
    let p = at_origin();
    let out = run(&world, &mut d, &mut pool, &p, None, &square(), drawn(), seed_for(0xffff));
    assert_eq!(out.result, Ok(0x1234));
    let root = d.owners()[0];
    let a = d.record(root).chain;
    let b = d.record(a).chain;
    assert_eq!(d.record(b).chain, NONE);
    for (h, cluster) in [(a, 3), (b, 5)] {
        let r = *d.record(h);
        assert_eq!((r.root, r.cluster), (root, ClusterId::new(cluster)));
        assert_eq!((r.colour, r.quads, r.lifetime), (0xff80_4000, 1, f(3.0)));
    }
    assert_eq!(d.head(2, ClusterId::new(3)), a);
}

/// With no cached draws the link draws, after the keep word, lifetime,
/// decay and colour in that order, each `top half * [0x45dc50]` stored as
/// f32; a tag with flag bit 0 leaves the cache set for the next link.
#[test]
fn draws_keep_then_lifetime_decay_colour() {
    let mut t = tag();
    t.flags = 1;
    let world = World::new(t);
    let mut d = store();
    let mut pool = Pool::new(0x14000);
    let p = at_origin();
    let seed = 0x0bad_cafe;
    let out = run(&world, &mut d, &mut pool, &p, None, &square(), DrawCache::default(), seed);
    assert_eq!(out.result, Ok(0x1234));
    let mut r = DecalRng::new(seed);
    let words: Vec<u32> = (0..4).map(|_| r.next_word()).collect();
    assert_eq!(out.rng, r);
    let draw = |w: u32| ((w as f64) * f64::from(f32::from_bits(tuning::DRAW_SCALE))) as f32;
    assert_eq!(out.cache.lifetime, f(draw(words[1])));
    assert_eq!(out.cache.decay, f(draw(words[2])));
    assert_eq!(out.cache.colour, f(draw(words[3])));
    assert!(out.cache.drawn);
}

/// Layers 0 and 1 ask the shade. Retail's answer is never lit, so the shade
/// lane stays 511; a lit answer gives the luminance `(g 0.587 + b 0.114) +
/// r 0.299` of its colour, floored after `* 511.5`.
#[test]
fn layers_0_and_1_take_the_shade() {
    for (layer, lit) in [(0, false), (1, true), (2, true)] {
        let mut world = World::new(DecalTag { layer, ..tag() });
        world.shade = Shade { colour: [f(0.5), f(0.25), f(1.0)], lit };
        let mut d = store();
        let mut pool = Pool::new(0x14000);
        let p = at_origin();
        let out = run(&world, &mut d, &mut pool, &p, None, &square(), drawn(), seed_for(0xffff));
        assert_eq!(out.result, Ok(0x1234));
        let asked = layer < 2;
        assert_eq!(world.shades.get(), u32::from(asked), "layer {layer}");
        let shade = if asked && lit { (0.25f32 * 0.587 + 1.0 * 0.114) + 0.5 * 0.299 } else { 1.0 };
        let lane = (shade * 511.5).floor() as u32;
        assert_eq!(vertex(&d, 0)[3], lane << 22, "layer {layer}");
    }
}

#[test]
fn refusals_come_before_the_allocation() {
    let world = World::new(tag());
    let p = at_origin();
    let none = Placement { cluster: ClusterId::NONE, ..at_origin() };
    let empty = WorkList::default();
    for (work, place, why) in [(&empty, &p, Refusal::EmptyWorkList), (&square(), &none, Refusal::NoCluster)] {
        let mut d = store();
        let mut pool = Pool::new(0x14000);
        let out = run(&world, &mut d, &mut pool, place, None, work, drawn(), seed_for(0xffff));
        assert_eq!(out.result, Err(why));
        assert!(pool.starts.is_empty());
    }
}

/// Each lane held to `[-1, 1]`, times 1023.5 (u, v) or 511.5 (the shade),
/// truncated, less one when inexact and negative:
///
/// | In | Scaled | Lane |
/// |---|---|---|
/// | -2 (held to -1) | -1023.5 | -1024, `0x400` in 11 bits |
/// | 2 (held to 1) | 1023.5 | 1023, `0x3ff` |
/// | 0.5, shade | 255.75 | 255 |
/// | -0.5 | -511.75 | -512, `0x600` |
/// | -0.0 | -0.0 | 0: the truncation is exact (`cmpneqss` sees -0 = 0) |
/// | -1, shade | -511.5 | -512, `0x200` in the top 10 bits |
/// | NaN | NaN | `cvttss2si`'s `0x80000000` and IE, not lowered (`cmpltss` is false); 0 in 11 bits |
#[test]
fn pack_vertex_word_clamps_and_floors() {
    let mut fp = fpu();
    assert_eq!(pack_vertex_word(&mut fp, [f(-2.0), f(2.0), f(0.5)]), 0xff << 22 | 0x3ff << 11 | 0x400);
    assert_eq!(pack_vertex_word(&mut fp, [f(-0.5), f(-0.0), f(-1.0)]), 0x200 << 22 | 0x600);
    assert_eq!(pack_vertex_word(&mut fp, [f(1.0), f(0.0), f(1.0)]), 0x1ff << 22 | 0x3ff);
    assert_eq!(fp.sse.mxcsr().unwrap() & simd::IE, 0);
    assert_eq!(pack_vertex_word(&mut fp, [f(f32::NAN), f(1.0), f(-3.0)]), 0x200 << 22 | 0x3ff << 11);
    assert_ne!(fp.sse.mxcsr().unwrap() & simd::IE, 0);
}

/// Red to green at 0.5 in hue (mode 1): red is hue 0, green `(b - r) /
/// delta + 2` = 2, over 6; they are a third apart, under 0.5, so the short
/// way: hue 1/6, full saturation and value, sextant 1 with no fraction:
/// `(q, v, p)` = yellow. The long way (mode 3) adds 1 to red's hue: `(1 +
/// 1/3) / 2` = 2/3, sextant 4: `(t, p, v)` = blue.
#[test]
fn hue_interpolation_takes_the_short_or_the_long_way() {
    let mut fp = fpu();
    let (red, green) = ([f(1.0), 0, 0], [0, f(1.0), 0]);
    assert_eq!(rgb_to_hsv(&mut fp.sse, red), [0, f(1.0), f(1.0)]);
    let yellow = interpolate_colour(&mut fp, 1, red, green, f(0.5));
    assert_eq!(pack_colour(&fp, yellow), 0xffff00);
    let blue = interpolate_colour(&mut fp, 3, red, green, f(0.5));
    assert_eq!(pack_colour(&fp, blue), 0x0000ff);
    // Per channel (mode 0 and 2) ignores the long-way bit.
    let mid = interpolate_colour(&mut fp, 2, red, green, f(0.5));
    assert_eq!(mid, [f(0.5), f(0.5), 0]);
    // A grey has no hue: value only.
    assert_eq!(hsv_to_rgb(&mut fp, [f(0.3), 0, f(0.75)]), [f(0.75); 3]);
}

#[test]
fn the_constants_are_the_images() {
    let v = |bits: u32| f32::from_bits(bits);
    assert_eq!(v(constants::HALF), 0.5);
    assert_eq!(v(constants::LIFT), 1.0 / 256.0);
    assert_eq!(v(constants::PACK_UV), 1023.5);
    assert_eq!(v(constants::PACK_SHADE), 511.5);
    assert_eq!(v(constants::SIXTH), 1.0 / 6.0);
    assert_eq!(constants::LUMA.map(v), [0.299, 0.587, 0.114]);
}
