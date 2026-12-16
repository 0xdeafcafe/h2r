//! Setup's behaviour as the lifted body has it: the draw order, the gate
//! and the history's slot, each refusal, the bases, the extents.

use level_geo::{ClusterId, EdgeId, PlaneId, SurfaceId, VertexId};

use super::setup::{SetupArgs, basis_from_plane, perpendicular, setup, sprite_rect};
use super::*;
use crate::decals::{DecalLimits, Decals, OverlapEntry};

pub(crate) fn f(v: f32) -> u32 {
    v.to_bits()
}

fn v(bits: u32) -> f32 {
    f32::from_bits(bits)
}

pub(crate) fn fpu() -> Fpu {
    Fpu::new(0x1f80, 0x027f)
}

/// A seed whose next step's top half is `word`.
pub(crate) fn seed_for(word: u16) -> u32 {
    const A: u32 = 0x0019_660d;
    const C: u32 = 0x3c6e_f35f;
    let mut inv = A;
    for _ in 0..5 {
        inv = inv.wrapping_mul(2u32.wrapping_sub(A.wrapping_mul(inv)));
    }
    let next = (u32::from(word) << 16) | 0x8000;
    next.wrapping_sub(C).wrapping_mul(inv)
}

/// The top halves the stream gives from `seed`.
fn words(seed: u32, n: usize) -> Vec<u32> {
    let mut r = DecalRng::new(seed);
    (0..n).map(|_| r.next_word()).collect()
}

#[derive(Clone, Debug)]
pub(crate) struct TestWorld {
    pub tag: DecalTag,
    pub bitmap: Bitmap,
    pub resident: bool,
    pub time: Option<GameTime>,
    pub words: CallerWords,
    pub flood: Vec<ClusterId>,
}

impl Default for TestWorld {
    fn default() -> Self {
        Self {
            tag: DecalTag { radius: [f(1.0), f(3.0)], bitmap: 7, maximum_sprite_extent: f(32.0), next: u32::MAX, ..DecalTag::default() },
            bitmap: Bitmap {
                layout: 0,
                sequences: vec![Sequence::default(); 3],
                images: vec![Image { width: 64, height: 32 }],
            },
            resident: true,
            time: Some(GameTime { valid: true, seconds_per_tick: f(1.0), tick: 5 }),
            words: CallerWords { hit: [f(4.0), f(5.0), f(6.0)], site: 2, stamp: 99 },
            flood: Vec::new(),
        }
    }
}

impl DecalWorld for TestWorld {
    fn surface(&self, _: SurfaceId) -> Option<SurfaceInfo> {
        None
    }
    fn edge(&self, _: EdgeId) -> Option<EdgeInfo> {
        None
    }
    fn vertex(&self, _: VertexId) -> Option<[u32; 3]> {
        None
    }
    fn plane(&self, _: PlaneId) -> Option<[u32; 4]> {
        None
    }
    fn edge_count(&self) -> usize {
        0
    }
    fn flood_clusters(&self, _: ClusterId, _: [u32; 3], _: u32, limit: usize, out: &mut Vec<ClusterId>) {
        out.extend(self.flood.iter().copied().take(limit));
    }
    fn decal_tag(&self, tag: u32) -> Option<DecalTag> {
        (tag == 1).then_some(self.tag)
    }
    fn bitmap(&self, tag: u32) -> Option<&Bitmap> {
        (tag == self.tag.bitmap).then_some(&self.bitmap)
    }
    fn image_resident(&self, _: u32, _: i16) -> bool {
        self.resident
    }
    fn time(&self) -> Option<GameTime> {
        self.time
    }
    fn caller_words(&self) -> CallerWords {
        self.words
    }
}

pub(crate) fn placement() -> Placement {
    Placement {
        position: [f(1.0), f(2.0), f(3.0)],
        cluster: ClusterId::new(0),
        plane: [f(0.0), f(0.0), f(1.0), f(0.0)],
        surface: SurfaceId::new(0),
    }
}

fn args(p: &Placement) -> SetupArgs<'_> {
    SetupArgs {
        tag: 1,
        placement: p,
        matrix: None,
        direction: [f(0.0), f(0.0), f(-1.0)],
        radius_scale: 0,
        scenario: false,
        sequence: None,
        skip_overlap: false,
    }
}

struct Run {
    result: Result<(), Refusal>,
    frame: Frame,
    cache: DrawCache,
    rng: DecalRng,
}

fn run(world: &TestWorld, decals: &mut Decals, seed: u32, a: &SetupArgs<'_>, cache: DrawCache) -> Run {
    let mut rng = DecalRng::new(seed);
    let mut frame = Frame::default();
    let mut cache = cache;
    let mut fp = fpu();
    let result = setup(world, decals, &mut rng, &mut fp, a, &mut frame, &mut cache);
    Run { result, frame, cache, rng }
}

fn store() -> Decals {
    let mut d = Decals::new(DecalLimits::RETAIL);
    d.reset();
    d
}

fn steps_taken(seed: u32, after: &DecalRng) -> usize {
    let mut r = DecalRng::new(seed);
    (0..16).find(|_| {
        let hit = r.seed() == after.seed();
        r.next_word();
        hit
    })
    .expect("the stream moved more than 16 steps")
}

#[test]
fn draws_angle_then_sequence_then_radius() {
    let world = TestWorld::default();
    let p = placement();
    let seed = 0x1234_5678;
    let r = run(&world, &mut store(), seed, &args(&p), DrawCache::default());
    assert_eq!(r.result, Ok(()));
    assert_eq!(steps_taken(seed, &r.rng), 3);
    let w = words(seed, 3);
    let draw = |w: u32| w as f64 * f64::from(v(tuning::DRAW_SCALE));
    let angle = (draw(w[0]) * f64::from(v(tuning::TWO_PI))) as f32;
    assert_eq!(r.cache.angle, angle.to_bits());
    assert_eq!(r.cache.sequence, ((w[1] as i32 * 2) as u32 >> 16) as i32);
    assert_eq!(u32::from(r.frame.sequence), ((w[1] * 2) >> 16).min(2));
    let frac = draw(w[2]) as f32;
    assert_eq!(r.cache.radius, frac.to_bits());
    assert_eq!(r.frame.radius, f((3.0 - 1.0) * frac + 1.0));
    assert!(!r.cache.drawn, "emit, not setup, marks the cache drawn");
}

#[test]
fn drawn_cache_draws_nothing() {
    let world = TestWorld::default();
    let p = placement();
    let cache = DrawCache { drawn: true, radius: f(0.5), angle: f(0.0), sequence: 7, ..DrawCache::default() };
    let r = run(&world, &mut store(), 42, &args(&p), cache);
    assert_eq!(r.result, Ok(()));
    assert_eq!(r.rng.seed(), 42);
    assert_eq!(r.frame.sequence, 2, "the cached sequence is held to the bitmap's");
    assert_eq!(r.frame.radius, f(2.0));
}

#[test]
fn caller_sequence_skips_its_draw() {
    let world = TestWorld::default();
    let p = placement();
    let a = SetupArgs { sequence: Some(9), ..args(&p) };
    let r = run(&world, &mut store(), 42, &a, DrawCache::default());
    assert_eq!(steps_taken(42, &r.rng), 2);
    assert_eq!(r.frame.sequence, 9, "the caller's sequence is not held to the bitmap's");
}

#[test]
fn no_sequences_draw_none() {
    let mut world = TestWorld::default();
    world.bitmap.sequences.clear();
    let p = placement();
    let r = run(&world, &mut store(), 42, &args(&p), DrawCache::default());
    assert_eq!(steps_taken(42, &r.rng), 2);
    assert_eq!(r.frame.sequence, 0);
}

#[test]
fn random_basis_turns_round_the_normal() {
    let world = TestWorld::default();
    let p = placement();
    let r = run(&world, &mut store(), 7, &args(&p), DrawCache::default());
    let b = r.frame.basis_in;
    assert_eq!(b.up, [f(0.0), f(0.0), f(1.0)]);
    assert_eq!(b.position, p.position);
    assert_eq!(b.scale, 0, "setup leaves the scale");
    let fw = b.forward.map(v);
    let lf = b.left.map(v);
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    assert!((dot(fw, fw) - 1.0).abs() < 1e-5);
    assert!((dot(lf, lf) - 1.0).abs() < 1e-5);
    assert!(dot(fw, lf).abs() < 1e-5);
    assert_eq!(fw[2], 0.0);
    // a = (0, 1, 0), b = n x a = (-1, 0, 0): forward = (-cos, -sin).
    let angle = f64::from(v(r.cache.angle));
    assert!((f64::from(fw[0]) + angle.cos()).abs() < 1e-6);
    assert!((f64::from(fw[1]) + angle.sin()).abs() < 1e-6);
}

#[test]
fn aligned_turns_to_the_direction_without_an_angle() {
    let mut world = TestWorld::default();
    world.tag.flags = flags::NO_RANDOM_ROTATION;
    let p = placement();
    let a = SetupArgs { direction: [f(0.0), f(-1.0), f(-1.0)], ..args(&p) };
    let r = run(&world, &mut store(), 42, &a, DrawCache::default());
    assert_eq!(steps_taken(42, &r.rng), 2, "sequence and radius only");
    assert_eq!(r.frame.basis_in.forward.map(v), [0.0, -1.0, 0.0]);
    assert_eq!(r.frame.basis_in.left.map(v), [-1.0, 0.0, 0.0]);
}

#[test]
fn aligned_needs_the_direction_into_the_surface() {
    let mut world = TestWorld::default();
    world.tag.flags = flags::NO_RANDOM_ROTATION;
    let p = placement();
    let a = SetupArgs { direction: [f(0.0), f(-1.0), f(0.0)], ..args(&p) };
    let r = run(&world, &mut store(), 42, &a, DrawCache::default());
    assert_eq!(steps_taken(42, &r.rng), 3, "a direction along the surface draws the angle");
}

#[test]
fn snapped_takes_the_nearest_compass_direction() {
    let mut world = TestWorld::default();
    world.tag.flags = flags::NO_RANDOM_ROTATION | flags::SNAP_TO_AXIS;
    let p = placement();
    let a = SetupArgs { direction: [f(0.0), f(-1.0), f(-1.0)], ..args(&p) };
    let r = run(&world, &mut store(), 42, &a, DrawCache::default());
    assert_eq!(steps_taken(42, &r.rng), 2);
    // Along the plane basis's forward (0, 1, 0) the direction is -1, so
    // entry 5, (1, 0), wins: a = forward, b = -left = (1, 0, 0).
    assert_eq!(r.frame.basis_in.forward.map(v), [-1.0, 0.0, 0.0]);
    assert_eq!(r.frame.basis_in.left.map(v), [0.0, -1.0, 0.0]);
}

#[test]
fn overlap_refuses_at_the_count_before_any_draw() {
    let mut world = TestWorld::default();
    world.tag.max_overlapping = 2;
    let p = placement();
    let mut d = store();
    let near = OverlapEntry { tag: 1, position: [f(1.5), f(2.0), f(3.0)], radius: f(1.0), ..OverlapEntry::default() };
    d.history_mut()[3] = near;
    d.history_mut()[10] = near;
    let before = d.history().to_vec();
    let r = run(&world, &mut d, 42, &args(&p), DrawCache::default());
    assert_eq!(r.result, Err(Refusal::Overlap));
    assert_eq!(r.rng.seed(), 42);
    assert_eq!(d.history(), &before[..]);
}

#[test]
fn overlap_counts_only_live_near_entries_of_the_tag() {
    let mut world = TestWorld::default();
    world.tag.max_overlapping = 1;
    let p = placement();
    let mut d = store();
    let near = OverlapEntry { tag: 1, position: [f(1.5), f(2.0), f(3.0)], radius: f(1.0), ..OverlapEntry::default() };
    d.history_mut()[0] = OverlapEntry { tag: 2, ..near };
    d.history_mut()[1] = OverlapEntry { expiry: f(4.0), ..near };
    d.history_mut()[2] = OverlapEntry { position: [f(100.0), f(2.0), f(3.0)], ..near };
    d.history_mut()[3] = OverlapEntry { radius: f(0.0), ..near };
    let r = run(&world, &mut d, 42, &args(&p), DrawCache::default());
    assert_eq!(r.result, Ok(()));
    // Entry 1 expired at 4 s (the clock reads 5 s): the first slot free to
    // take.
    assert_eq!(d.history()[1].tag, 1);
    assert_eq!(d.history()[1].position, p.position);
}

#[test]
fn history_takes_the_first_empty_slot_and_writes_the_caller_words() {
    let mut world = TestWorld::default();
    world.tag.max_overlapping = 5;
    world.tag.overlap_scale = f(2.0);
    world.tag.lifetime = [f(1.0), f(10.0)];
    let p = placement();
    let mut d = store();
    d.history_mut()[0] = OverlapEntry { tag: 3, stamp: 1, ..OverlapEntry::default() };
    run(&world, &mut d, 42, &args(&p), DrawCache::default());
    let e = d.history()[1];
    assert_eq!(e.tag, 1);
    assert_eq!(e.radius, f(6.0), "the upper radius times the overlap scale");
    assert_eq!(e.hit, world.words.hit);
    assert_eq!(e.site, 2);
    assert_eq!(e.stamp, 99);
    assert_eq!(e.expiry, f(15.0), "the upper lifetime past the clock");
}

#[test]
fn history_overwrites_the_least_stamp_ties_to_the_later() {
    let mut world = TestWorld::default();
    world.tag.max_overlapping = 5;
    let p = placement();
    let mut d = store();
    for (i, e) in d.history_mut().iter_mut().enumerate() {
        *e = OverlapEntry { tag: 3, stamp: 10 + i as u32, ..OverlapEntry::default() };
    }
    d.history_mut()[4].stamp = 2;
    d.history_mut()[9].stamp = 2;
    run(&world, &mut d, 42, &args(&p), DrawCache::default());
    assert_eq!(d.history()[9].tag, 1);
    assert_eq!(d.history()[4].tag, 3);
}

#[test]
fn history_takes_an_expired_entry_at_once() {
    let mut world = TestWorld::default();
    world.tag.max_overlapping = 5;
    let p = placement();
    let mut d = store();
    for (i, e) in d.history_mut().iter_mut().enumerate() {
        *e = OverlapEntry { tag: 3, stamp: 10 + i as u32, ..OverlapEntry::default() };
    }
    d.history_mut()[2].stamp = 1;
    d.history_mut()[6].expiry = f(4.0);
    run(&world, &mut d, 42, &args(&p), DrawCache::default());
    assert_eq!(d.history()[6].tag, 1);
    assert_eq!(d.history()[2].tag, 3);
}

#[test]
fn skipped_gate_leaves_the_history() {
    let mut world = TestWorld::default();
    world.tag.max_overlapping = 1;
    let p = placement();
    let mut d = store();
    let a = SetupArgs { skip_overlap: true, ..args(&p) };
    run(&world, &mut d, 42, &a, DrawCache::default());
    assert!(d.history().iter().all(|e| e.tag == 0));
}

#[test]
fn the_matrix_moves_the_history_not_the_frame() {
    let mut world = TestWorld::default();
    world.tag.max_overlapping = 1;
    let p = placement();
    let m = Basis {
        scale: f(1.0),
        forward: [f(1.0), f(0.0), f(0.0)],
        left: [f(0.0), f(1.0), f(0.0)],
        up: [f(0.0), f(0.0), f(1.0)],
        position: [f(10.0), f(0.0), f(0.0)],
    };
    let mut d = store();
    let a = SetupArgs { matrix: Some(&m), ..args(&p) };
    let r = run(&world, &mut d, 42, &a, DrawCache::default());
    assert_eq!(d.history()[0].position.map(v), [11.0, 2.0, 3.0]);
    assert_eq!(r.frame.basis_in.position, p.position);
}

#[test]
fn not_resident_refuses_unless_scenario() {
    let mut world = TestWorld::default();
    world.resident = false;
    let p = placement();
    let r = run(&world, &mut store(), 42, &args(&p), DrawCache::default());
    assert_eq!(r.result, Err(Refusal::NotResident));
    assert_eq!(steps_taken(42, &r.rng), 3, "the draws come before the refusal");
    let a = SetupArgs { scenario: true, ..args(&p) };
    assert_eq!(run(&world, &mut store(), 42, &a, DrawCache::default()).result, Ok(()));
}

#[test]
fn square_extents_keep_the_aspect() {
    let mut world = TestWorld::default();
    world.tag.flags = flags::PRESERVE_ASPECT;
    let p = placement();
    let cache = DrawCache { drawn: true, radius: f(0.5), ..DrawCache::default() };
    let r = run(&world, &mut store(), 42, &args(&p), cache);
    assert_eq!(r.frame.extents_in.map(v), [-2.0, 2.0, -1.0, 1.0]);
    assert_eq!(r.frame.rect.map(v), [0.0, 1.0, 0.0, 1.0]);
    assert!(!r.frame.sprite_found);
}

#[test]
fn normal_range_starts_at_the_normal() {
    let world = TestWorld::default();
    let p = placement();
    let r = run(&world, &mut store(), 42, &args(&p), DrawCache::default());
    assert_eq!(r.frame.normal_range, [[f(0.0); 2], [f(0.0); 2], [f(1.0); 2]]);
}

fn sprite_bitmap() -> Bitmap {
    let sprite = Sprite { image: 0, rect: [f(0.0), f(0.5), f(0.0), f(0.25)], registration: [f(0.25), f(0.125)] };
    Bitmap { layout: LAYOUT_SPRITES, sequences: vec![Sequence { sprites: vec![sprite] }], images: vec![Image { width: 64, height: 32 }] }
}

#[test]
fn sprite_rect_centres_the_registration_point() {
    let tag = TestWorld::default().tag;
    let s = sprite_rect(&mut fpu(), &tag, &sprite_bitmap(), 0, 0, f(2.0)).unwrap();
    assert_eq!(s.rect, [f(0.0), f(0.5), f(0.0), f(0.25)]);
    assert_eq!(s.extents.map(v), [-1.0, 1.0, -0.25, 0.25]);
    assert_eq!(s.image, 0);
}

#[test]
fn sprite_rect_refuses_past_each_count() {
    let tag = TestWorld::default().tag;
    let b = sprite_bitmap();
    assert!(sprite_rect(&mut fpu(), &tag, &b, 1, 0, f(2.0)).is_none());
    assert!(sprite_rect(&mut fpu(), &tag, &b, 0, 1, f(2.0)).is_none());
    let mut far = b.clone();
    far.sequences[0].sprites[0].image = 1;
    assert!(sprite_rect(&mut fpu(), &tag, &far, 0, 0, f(2.0)).is_none());
    let none = DecalTag { bitmap: u32::MAX, ..tag };
    assert!(sprite_rect(&mut fpu(), &none, &b, 0, 0, f(2.0)).is_none());
}

#[test]
fn setup_uses_the_sprite_on_a_sprite_sheet() {
    let mut world = TestWorld::default();
    world.bitmap = sprite_bitmap();
    let p = placement();
    let cache = DrawCache { drawn: true, radius: f(0.5), ..DrawCache::default() };
    let r = run(&world, &mut store(), 42, &args(&p), cache);
    assert!(r.frame.sprite_found);
    assert_eq!(r.frame.extents_in.map(v), [-1.0, 1.0, -0.25, 0.25]);
}

#[test]
fn perpendicular_builds_on_the_smallest_component() {
    let n = |a: f32, b: f32, c: f32| [f(a), f(b), f(c)];
    assert_eq!(perpendicular(&mut fpu(), n(1.0, 0.0, 0.0)), [f(0.0), f(0.0), f(1.0)], "0 - 0 is +0");
    assert_eq!(perpendicular(&mut fpu(), n(0.0, 1.0, 0.0)).map(v), [0.0, 0.0, -1.0]);
    assert_eq!(perpendicular(&mut fpu(), n(0.6, 0.8, 0.0)).map(v), [0.8, -0.6, 0.0]);
}

#[test]
fn basis_from_plane_is_the_plane_s_own() {
    let b = basis_from_plane(&mut fpu(), [f(0.0), f(0.0), f(1.0), f(5.0)]);
    assert_eq!(b.scale, f(1.0));
    assert_eq!(b.forward.map(v), [0.0, 1.0, 0.0]);
    assert_eq!(b.left.map(v), [-1.0, 0.0, 0.0]);
    assert_eq!(b.up.map(v), [0.0, 0.0, 1.0]);
    assert_eq!(b.position.map(v), [0.0, 0.0, 5.0]);
}

#[test]
fn unresolved_tag_is_a_gap() {
    let world = TestWorld::default();
    let p = placement();
    let a = SetupArgs { tag: 2, ..args(&p) };
    let result = std::panic::catch_unwind(|| {
        let mut d = store();
        run(&world, &mut d, 42, &a, DrawCache::default()).result
    });
    // Under `H2_GAPS=panic` (every xtask run) the gap panics; otherwise it
    // refuses.
    if let Ok(r) = result {
        assert_eq!(r, Err(Refusal::Unresolved));
    }
}

#[test]
fn seed_for_gives_the_word() {
    for w in [0u16, 1, 0x1999, 0xffff] {
        assert_eq!(DecalRng::new(seed_for(w)).next_word(), u32::from(w));
    }
}

#[test]
fn work_list_and_scratch_take_the_limits() {
    let l = DecalLimits::RETAIL;
    let w = WorkList::new(&l);
    assert!(w.fits(0x400, &l));
    assert!(!w.fits(0x401, &l));
    assert!(ClipScratch::new(&l).buffers.iter().all(|b| b.capacity() >= 12));
}
