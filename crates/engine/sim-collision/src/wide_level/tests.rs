//! The wide hit store: keys, replacement, held hits, clearing and its
//! bounds; and the installed level the readers and the world go through.
use super::*;
use crate::Segment;
use crate::bsp::{NONE, encode_collision};
use crate::synth::{self, CONSTS, Image};

fn hit(record: u32, tick: u32, surface: u32) -> WideHit {
    WideHit {
        record,
        tick,
        bsp: 0,
        leaf: LeafId::new(1),
        surface: SurfaceId::new(surface),
        plane: PlaneId::new(0),
        flip: false,
        flags: 0,
        breakable: 0,
    }
}

#[test]
fn a_record_s_newer_hit_replaces_its_older_one() {
    let mut hits = WideHits::new();
    hits.insert(hit(0x100, 7, 1));
    hits.insert(hit(0x100, 7, 2));
    hits.insert(hit(0x100, 8, 3));
    assert_eq!(hits.len(), 2);
    assert_eq!(hits.surface(0x100, 7), Some((0, SurfaceId::new(2))));
    assert_eq!(hits.surface(0x100, 8), Some((0, SurfaceId::new(3))));
    assert!(hits.forget(0x100, 7));
    assert!(!hits.forget(0x100, 7));
    assert_eq!(hits.surface(0x100, 7), None);
}

#[test]
fn a_result_that_is_not_a_wide_hit_forgets_the_record_s_hits() {
    let mut hits = WideHits::new();
    hits.insert(hit(0x100, 7, 1));
    hits.insert(hit(0x100, 8, 2));
    hits.insert(hit(0x200, 8, 3));
    assert!(hits.forget_record(0x100));
    assert!(!hits.forget_record(0x100));
    assert_eq!((hits.surface(0x100, 7), hits.surface(0x100, 8)), (None, None));
    assert_eq!(hits.surface(0x200, 8), Some((0, SurfaceId::new(3))));
}

/// The pane break's seed: the latest hit of the tick on the BSP and pane.
#[test]
fn the_latest_hit_of_the_tick_on_a_pane_seeds_its_break() {
    let pane = |record: u32, tick: u32, surface: u32, breakable: u8| WideHit {
        flags: crate::bsp::SURFACE_BREAKABLE,
        breakable,
        ..hit(record, tick, surface)
    };
    let mut hits = WideHits::new();
    hits.insert(pane(0x100, 7, 1, 4));
    hits.insert(pane(0x200, 7, 2, 4));
    hits.insert(pane(0x300, 7, 3, 5));
    hits.insert(hit(0x400, 7, 9));
    hits.insert(pane(0x500, 6, 8, 4));
    let surface = |hits: &WideHits, bsp, breakable, tick| hits.latest_pane(bsp, breakable, tick).map(|h| h.surface.get());
    assert_eq!(surface(&hits, 0, 4, 7), Some(2), "the latest of the tick");
    assert_eq!(surface(&hits, 0, 5, 7), Some(3));
    assert_eq!(surface(&hits, 0, 0, 7), None, "a hit without the breakable flag is no pane");
    assert_eq!(surface(&hits, 0, 4, 6), Some(8));
    assert_eq!(surface(&hits, 1, 4, 7), None, "another BSP's");
}

/// The rest record: a held hit outlives its tick, the record's next copy
/// replaces it, a copy of a result with no wide hit drops it.
#[test]
fn a_held_hit_lasts_across_ticks_until_its_record_is_written_again() {
    const J: u32 = 0x100;
    const REST: u32 = 0x8000;
    let mut hits = WideHits::new();
    hits.insert(hit(J, 7, 70_000));
    assert!(hits.hold(J, 7, REST));
    assert_eq!(hits.held(REST).map(|h| (h.record, h.surface)), Some((REST, SurfaceId::new(70_000))));
    // Ticks go by and J's own hits are cleared: the held one stays.
    hits.clear(20);
    assert!(hits.is_empty());
    assert_eq!(hits.held(REST).map(|h| h.surface), Some(SurfaceId::new(70_000)));
    // The record is written again from a newer wide hit: replaced.
    hits.insert(hit(J, 21, 80_000));
    assert!(hits.hold(J, 21, REST));
    assert_eq!(hits.held_len(), 1);
    assert_eq!(hits.held(REST).map(|h| (h.tick, h.surface)), Some((21, SurfaceId::new(80_000))));
    // Then from a result with no wide hit (the wrong tick names none):
    // the record holds none.
    assert!(!hits.hold(J, 22, REST));
    assert_eq!(hits.held(REST), None);
    assert!(!hits.release(REST));
    // A release drops one explicitly.
    assert!(hits.hold(J, 21, REST + 4));
    assert!(hits.release(REST + 4));
    assert_eq!(hits.held_len(), 0);
}

#[test]
fn clearing_a_tick_drops_the_hits_before_it() {
    let mut hits = WideHits::new();
    for tick in 0..4 {
        hits.insert(hit(0x100 + tick, tick, tick));
    }
    hits.clear(2);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits.surface(0x101, 1), None);
    assert_eq!(hits.surface(0x102, 2), Some((0, SurfaceId::new(2))));
}

#[test]
fn past_the_bound_the_oldest_hit_goes_and_is_counted() {
    let mut hits = WideHits::new();
    let n = MAX_WIDE_HITS as u32;
    for i in 0..n + 3 {
        hits.insert(hit(4 * i, 9, i));
    }
    assert_eq!((hits.len(), hits.dropped()), (MAX_WIDE_HITS, 3));
    assert_eq!(hits.surface(0, 9), None);
    assert_eq!(hits.surface(4 * 3, 9), Some((0, SurfaceId::new(3))));
    assert_eq!(hits.surface(4 * (n + 2), 9), Some((0, SurfaceId::new(n + 2))));
}

#[test]
fn past_their_own_bound_the_oldest_held_hit_goes_and_is_counted() {
    assert_eq!(MAX_HELD_HITS, 0x7fff);
    let mut hits = WideHits::new();
    hits.insert(hit(0x100, 9, 5));
    let n = MAX_HELD_HITS as u32;
    for i in 0..n + 2 {
        assert!(hits.hold(0x100, 9, 0x10_0000 + 4 * i));
    }
    assert_eq!((hits.held_len(), hits.held_dropped()), (MAX_HELD_HITS, 2));
    assert_eq!((hits.len(), hits.dropped()), (1, 0), "J's hits have their own bound");
    assert_eq!(hits.held(0x10_0000), None);
    assert!(hits.held(0x10_0000 + 4 * (n + 1)).is_some());
}

#[test]
fn a_level_takes_a_block_whole_or_not_at_all() {
    const AT: u32 = 0x1000;
    let b = synth::wall(0);
    let mut img = Image::new(0, AT as usize + b.size() as usize);
    b.write(AT, |a, d| img.put(a, d));
    let header = Bsp::read_header(&img, AT).unwrap();
    let wide = Bsp::decode(&img, AT, header, &CONSTS).unwrap().wide(&img).unwrap();
    let block = encode_collision(&[wide.clone(), wide]);
    let mut level = WideLevel::new();
    let refused = level.add_block(&block, &GeoLimits::RETAIL, &CONSTS, &[AT]);
    assert_eq!(refused.unwrap_err().field, "names");
    assert!(level.is_empty());
    assert_eq!(level.add_block(&block, &GeoLimits::RETAIL, &CONSTS, &[]), Ok(0));
    assert_eq!(level.add_block(&block, &GeoLimits::RETAIL, &CONSTS, &[AT, AT + 0x40]), Ok(2));
    assert_eq!(level.len(), 4);
    assert_eq!(level.named(AT + 0x40).map(|(id, _)| id), Some(3));
    assert!(level.named(0).is_none());
    assert!(level.bsp(1).is_some_and(|b| b.is_wide() && b.addr() == 0));
}

#[test]
fn a_level_answers_each_structure_surface_s_path_ref() {
    const AT: u32 = 0x1000;
    let b = synth::wall(0);
    let mut img = Image::new(0, AT as usize + b.size() as usize);
    b.write(AT, |a, d| img.put(a, d));
    let header = Bsp::read_header(&img, AT).unwrap();
    let wide = Bsp::decode(&img, AT, header, &CONSTS).unwrap().wide(&img).unwrap();
    let n = wide.surfaces.len();
    let block = encode_collision(&[wide.clone(), wide]);
    let mut level = WideLevel::new();
    assert_eq!(level.path_ref(0, 0), None, "no block");
    let first = level.add_block(&block, &GeoLimits::RETAIL, &CONSTS, &[]).unwrap();
    // One ref per surface, or nothing is set.
    let e = level.set_path_refs(first, vec![1; n + 1]).unwrap_err();
    assert_eq!(e.to_string(), format!("geo: path refs: surfaces {}", n + 1));
    assert_eq!(level.set_path_refs(9, vec![1; n]).unwrap_err().to_string(), "geo: path refs: bsp 9");
    let refs: Vec<u32> = (0..n as u32).map(|s| if s == 1 { level_geo::paths::NONE } else { 0x8000_0000 | s }).collect();
    level.set_path_refs(first, refs.clone()).unwrap();
    for (s, &r) in refs.iter().enumerate() {
        assert_eq!(level.path_ref(first, s as u32), Some(r));
    }
    assert_eq!(level.path_ref(first, n as u32), None, "past the surfaces");
    assert_eq!(level.path_ref(first + 1, 0), None, "a definition's BSP has no refs");
}

#[test]
fn a_level_holds_its_lit_block_one_owner_per_bsp() {
    use level_geo::lit::{Lit, Owner};
    const AT: u32 = 0x1000;
    let b = synth::wall(0);
    let mut img = Image::new(0, AT as usize + b.size() as usize);
    b.write(AT, |a, d| img.put(a, d));
    let header = Bsp::read_header(&img, AT).unwrap();
    let wide = Bsp::decode(&img, AT, header, &CONSTS).unwrap().wide(&img).unwrap();
    let block = encode_collision(&[wide.clone(), wide]);
    let mut level = WideLevel::new();
    assert!(level.lit().is_none(), "no block");
    let first = level.add_block(&block, &GeoLimits::RETAIL, &CONSTS, &[]).unwrap();
    let lit = |n: usize| Lit { owners: vec![Owner::default(); n] };
    // An owner for a BSP the level lacks, or a first it lacks, sets nothing.
    assert_eq!(level.set_lit(first, lit(3)).unwrap_err().to_string(), "geo: lit: owners 3");
    assert_eq!(level.set_lit(9, lit(1)).unwrap_err().to_string(), "geo: lit: bsp 9");
    assert!(level.lit().is_none());
    level.set_lit(first, lit(2)).unwrap();
    let (id, held) = level.lit().unwrap();
    assert_eq!((id, held.owners.len()), (first, 2));
}

/// The one test of the installed level, so no other test of this crate
/// sees a level installed: the readers, J's held hits and the world's
/// lookup. The name is an address no other test's BSP lies at.
#[test]
fn the_installed_level_answers_the_readers() {
    const AT: u32 = 0x1000;
    const NAME: u32 = 0x00e1_0000;
    const RECORD: u32 = 0x00d0_0000;
    const REST: u32 = 0x00d1_0000;
    let b = synth::wall(0);
    let mut img = Image::new(0, AT as usize + b.size() as usize);
    b.write(AT, |a, d| img.put(a, d));
    let header = Bsp::read_header(&img, AT).unwrap();
    let wide = Bsp::decode(&img, AT, header, &CONSTS).unwrap().wide(&img).unwrap();
    let mut level = WideLevel::new();
    let id = level
        .add_block(&encode_collision(&[wide]), &GeoLimits::RETAIL, &CONSTS, &[NAME])
        .unwrap();
    let bsp = level.bsp(id).unwrap().clone();
    assert!(!installed() && named(NAME).is_none());
    assert!(structure_geo().is_none());
    let mut geo = StructureGeo::new();
    let wall = physics::order(1, &[]).next().unwrap();
    let key = geo.push(wall, &[[0; 3], [1, 0, 0], [0, 1, 0]], 3).unwrap();
    level.set_physics(geo);
    install(level);
    assert!(installed());
    let installed_geo = structure_geo().expect("installed with its collidables");
    assert_eq!(installed_geo.polygon(key).map(|(ring, m)| (ring.len(), m)), Some((3, 3)));
    assert_eq!(named(NAME).map(|(i, b)| (i, Arc::ptr_eq(&b, &bsp))), Some((id, true)));
    assert!(named(0).is_none() && named(AT).is_none());

    // The world hands the wide BSP for its name without reading a header:
    // the guest image holds nothing at the name.
    static EPOCH: sim_core::Epoch = sim_core::Epoch::new();
    let world = crate::CollisionWorld::new(&EPOCH);
    let got = world.bsp(&img, NAME, || panic!("a wide BSP is not decoded")).unwrap();
    assert!(Arc::ptr_eq(&got, &bsp));
    assert_eq!(world.stats().bsps, 0, "nothing of it is held in the world's budget");

    let q = Segment {
        flags: 1,
        breakable_count: 0x100,
        mask: 0,
        start: [-2.0f32, 0.0, 0.0].map(f32::to_bits),
        delta: [4.0f32, 0.0, 0.0].map(f32::to_bits),
        fraction: 1.0f32.to_bits(),
        listed: 0,
        prev_leaf: NONE,
        prev_kind: 0,
        plane: NONE,
    };
    let h = bsp.vector_test(&img, &q, 0, 0, q.fraction).unwrap().hit.unwrap();
    assert_eq!(h.plane_addr, 0, "no address is made from a wide index");
    hits().insert(WideHit::new(id, &h, RECORD, 5));
    assert_eq!(surface_of(RECORD, 5), Some((id, SurfaceId::new(0))));
    let plane = plane_of(RECORD, 5).unwrap();
    assert_eq!((plane.id, plane.flip), (PlaneId::new(0), false));
    assert_eq!(plane.plane, [1.0f32.to_bits(), 0, 0, 0]);
    // The item's rest record copies it in tick 5 and reads it later.
    assert!(hits().hold(RECORD, 5, REST));
    clear_hits(6);
    assert_eq!(surface_of(RECORD, 5), None);
    assert_eq!(held_surface_of(REST), Some((id, SurfaceId::new(0))));
    assert_eq!(held_plane_of(REST), Some(plane));

    hits().insert(WideHit::new(id, &h, RECORD, 6));
    install(WideLevel::new());
    assert!(super::level().is_none() && !installed());
    assert!(structure_geo().is_none(), "the collidables go with their level");
    assert!(named(NAME).is_none());
    assert_eq!(surface_of(RECORD, 6), None, "the hits go with their level");
    assert_eq!(held_surface_of(REST), None, "and the held ones");
}

/// Panes answered from a list of the broken ones, or a mask that does not
/// read at `0x1234`.
struct Broken(Vec<Pane>, bool);

impl Panes for Broken {
    fn whole(&self, pane: Pane) -> Result<bool, u32> {
        if self.1 {
            return Err(0x1234);
        }
        Ok(!self.0.contains(&pane))
    }
}

#[test]
fn a_broken_pane_s_key_is_dropped_and_no_gap() {
    let tri = [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].map(|p| p.map(f32::to_bits));
    let mut geo = StructureGeo::new();
    let mut order = physics::order(2, &[(1, 1)]);
    let (own, plain, placed) = (order.next().unwrap(), order.next().unwrap(), order.next().unwrap());
    let a = geo.push_pane(own, &tri, 0, Some(3)).unwrap();
    let b = geo.push_pane(placed, &tri, 0, Some(3)).unwrap();
    let c = geo.push(plain, &tri, 0).unwrap();
    let structure = Pane { breakable: 3, instance: u32::MAX };
    let instance = Pane { breakable: 3, instance: 0 };
    assert_eq!(geo.pane(0), Some(structure));
    assert_eq!(geo.pane(1), Some(instance));
    assert_eq!(geo.pane(2), None);
    let whole = |k| KeyAnswer::of(&geo, k, &Whole);
    assert_eq!([a, b, c].map(whole), [KeyAnswer::Polygon; 3]);
    // The structure's pane 3 broken: its key goes, the instance's pane 3
    // (another bit) and the plain surface stand.
    let broken = Broken(vec![structure], false);
    assert_eq!([a, b, c].map(|k| KeyAnswer::of(&geo, k, &broken)), [KeyAnswer::Broken, KeyAnswer::Polygon, KeyAnswer::Polygon]);
    assert_eq!([a, b, c].map(|k| keeps(&geo, k, &broken)), [Ok(false), Ok(true), Ok(true)]);
    // A mask that does not read is a gap for a pane's key only.
    let unread = Broken(vec![], true);
    assert_eq!(KeyAnswer::of(&geo, a, &unread), KeyAnswer::MaskUnread(0x1234));
    assert!(keeps(&geo, a, &unread).unwrap_err().contains("mask word at 0x00001234"));
    assert_eq!(keeps(&geo, c, &unread), Ok(true));
}

#[test]
fn the_guest_s_mask_is_read_as_retail_s_pane_test_reads_it() {
    // [0x4ed280] = 0x1000, structure 2: its panes at 0x1000 + 1 + 64, an
    // instance's at 0x1000 + 0x201 + 0x800 + instance.
    use crate::GuestRead;
    struct Mem;
    impl GuestRead for Mem {
        fn read(&self, addr: u32, dst: &mut [u8]) -> Result<(), crate::Fault> {
            let word: u32 = match addr {
                PANE_BITS => 0x1000,
                crate::layout::BSP_INDEX => 2,
                // Structure panes 32..64, pane 33 whole.
                0x1045 => 1 << 1,
                // Instance 5's panes 0..32, pane 7 whole.
                0x1a06 => 1 << 7,
                _ => return Err(crate::Fault { addr }),
            };
            dst.copy_from_slice(&word.to_le_bytes()[..dst.len()]);
            Ok(())
        }
    }
    let panes = GuestPanes(&Mem);
    assert_eq!(panes.whole(Pane { breakable: 33, instance: u32::MAX }), Ok(true));
    assert_eq!(panes.whole(Pane { breakable: 34, instance: u32::MAX }), Ok(false));
    assert_eq!(panes.whole(Pane { breakable: 7, instance: 5 }), Ok(true));
    assert_eq!(panes.whole(Pane { breakable: 6, instance: 5 }), Ok(false));
    assert_eq!(panes.whole(Pane { breakable: 40, instance: 5 }), Err(0x1a0a));
}
