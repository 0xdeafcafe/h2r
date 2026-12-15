//! The wide hit store: keys, replacement, copies, clearing and its bound;
//! and the installed level the readers go through.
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
fn a_copy_names_the_same_hit() {
    let mut hits = WideHits::new();
    hits.insert(hit(0x100, 7, 70_000));
    assert!(hits.copy(0x100, 0x200, 7));
    assert_eq!(hits.surface(0x200, 7), Some((0, SurfaceId::new(70_000))));
    // A copy of a record with no wide hit leaves the target with none.
    assert!(!hits.copy(0x300, 0x200, 7));
    assert_eq!(hits.surface(0x200, 7), None);
    assert_eq!(hits.surface(0x100, 7), Some((0, SurfaceId::new(70_000))));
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

/// The one test of the installed level and its hits: the readers W3c's
/// replacements call.
#[test]
fn the_installed_level_answers_the_readers() {
    const AT: u32 = 0x1000;
    const RECORD: u32 = 0x00d0_0000;
    let b = synth::wall(0);
    let mut img = Image::new(0, AT as usize + b.size() as usize);
    b.write(AT, |a, d| img.put(a, d));
    let header = Bsp::read_header(&img, AT).unwrap();
    let wide = Bsp::decode(&img, AT, header, &CONSTS).unwrap().wide(&img).unwrap();
    let mut level = WideLevel::new();
    let id = level
        .add_block(&encode_collision(&[wide]), &GeoLimits::RETAIL, &CONSTS, &[AT])
        .unwrap();
    let bsp = level.bsp(id).unwrap().clone();
    install(level);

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
    hits().insert(WideHit::new(id, &h, RECORD, 5));
    assert_eq!(surface_of(RECORD, 5), Some((id, SurfaceId::new(0))));
    let plane = plane_of(RECORD, 5).unwrap();
    assert_eq!((plane.id, plane.flip), (PlaneId::new(0), false));
    assert_eq!(plane.plane, [1.0f32.to_bits(), 0, 0, 0]);
    clear_hits(6);
    assert_eq!(surface_of(RECORD, 5), None);

    hits().insert(WideHit::new(id, &h, RECORD, 6));
    install(WideLevel::new());
    assert!(super::level().is_none());
    assert_eq!(surface_of(RECORD, 6), None, "the hits go with their level");
}
