//! Queries on BSPs built from the collision block ([`Bsp::from_wide`]): a
//! retail-sized BSP answers as its guest decode does, and a BSP past every
//! retail cap answers with its 32-bit ids, read back through
//! [`WideHit`].
use super::*;
use crate::bsp::boundary::{self, SURFACE};
use crate::bsp::point::PointResult;
use crate::synth::{self, Builder, CONSTS, Image, Rng};
use crate::wide_level::{WideHit, WideHits, WideLevel, WidePlane};
use crate::world::MAP_BUDGET;
use crate::{Outcome, Segment};
use level_geo::ids::{LeafId, PlaneId, SurfaceId};
use sim_core::det::Fp;

const AT: u32 = 0x1000;
/// The breakable mask words, below the BSP.
const MASK: u32 = 0x100;
const MASK_WORDS: [u32; 8] = [
    0x5a5a_a5a5,
    0x0000_0ff0,
    0xffff_ffff,
    0,
    1,
    0x8000_0000,
    0x1234_5678,
    0xdead_beef,
];
const RETAIL: GeoLimits = GeoLimits::RETAIL;

const SQUARE: [[f32; 3]; 4] = [
    [0.0, -4.0, -4.0],
    [0.0, 4.0, -4.0],
    [0.0, 4.0, 4.0],
    [0.0, -4.0, 4.0],
];

fn put_mask(img: &mut Image) {
    for (i, &w) in MASK_WORDS.iter().enumerate() {
        img.word(MASK + 4 * i as u32, w);
    }
}

fn image(b: &Builder) -> Image {
    let mut img = Image::new(0, AT as usize + b.size() as usize + 0x100);
    b.write(AT, |a, d| img.put(a, d));
    put_mask(&mut img);
    img
}

/// Guest memory holding the mask words and nothing else: all a query on
/// a wide BSP reads.
fn mask_only() -> Image {
    let mut img = Image::new(MASK, 4 * MASK_WORDS.len());
    put_mask(&mut img);
    img
}

/// The guest decode, with every ring cached (`MAP_BUDGET`) or none (0).
fn guest(img: &Image, ring_bytes: u64) -> Bsp {
    let header = Bsp::read_header(img, AT).unwrap();
    Bsp::decode_with_ring_limit(img, AT, header, &CONSTS, ring_bytes).unwrap()
}

/// The guest decode written to a collision block, read back under the
/// retail limits and built with no guest behind it.
fn through_block(img: &Image) -> Bsp {
    let wide = guest(img, MAP_BUDGET).wide(img).unwrap();
    let block = encode_collision(&[wide]);
    let mut bsps = decode_collision(&block, &RETAIL).unwrap();
    assert_eq!(bsps.len(), 1);
    Bsp::from_wide(&bsps.remove(0), &CONSTS, Some(AT)).unwrap()
}

/// Two two-sided leaves either side of `x = 0`, each with a flipped
/// reference onto it; surface 0 breakable (index 3) with its ring the
/// square round the origin.
fn two_sided(reversed: bool) -> Builder {
    let mut b = Builder::default();
    b.planes.push([1.0, 0.0, 0.0, 0.0]);
    b.nodes.push((0, synth::leaf(0), synth::leaf(1)));
    b.leaves.push((1, 1, 0));
    b.leaves.push((1, 1, 1));
    b.refs.push((0x8000, synth::surface(0)));
    b.refs.push((0x8000, synth::surface(0)));
    let edge = b.ring(0, &SQUARE, reversed);
    b.surfaces.push((0x8000, edge, 8, 3, 3));
    b
}

fn bits(v: [f32; 3]) -> [u32; 3] {
    v.map(f32::to_bits)
}

fn segment(
    start: [f32; 3],
    delta: [f32; 3],
    flags: u32,
    mask: u32,
    breakable_count: u16,
) -> Segment {
    Segment {
        flags,
        breakable_count,
        mask,
        start: bits(start),
        delta: bits(delta),
        fraction: 1.0f32.to_bits(),
        listed: 0,
        prev_leaf: NONE,
        prev_kind: 0,
        plane: NONE,
    }
}

/// A guest BSP's outcome with the words that name guest memory or pack
/// an id cleared, once the plane word is checked to be the narrowed id.
fn retail_form(mut o: Outcome) -> Outcome {
    if let Some(h) = &mut o.hit {
        assert_eq!(boundary::plane_word(h.surface_plane, h.flip), Ok(h.plane));
        h.plane_addr = 0;
        h.plane = 0;
    }
    o
}

/// A wide BSP's outcome the same way: it has no plane word.
fn wide_form(mut o: Outcome) -> Outcome {
    if let Some(h) = &mut o.hit {
        assert_eq!(h.plane, 0, "a wide hit has no guest plane word");
        h.plane_addr = 0;
    }
    o
}

/// The point walk's answer less the guest address of the node cursor.
fn point_form(p: PointResult) -> (u32, u32, u32) {
    (p.leaf, p.distance, p.x_product)
}

/// `b` with no surface marked breakable: a wide BSP holds none
/// ([`Bsp::from_wide`] refuses one), so the twin compares the rest.
fn without_breakables(b: &Builder) -> Builder {
    let mut b = b.clone();
    for s in &mut b.surfaces {
        s.2 &= !SURFACE_BREAKABLE;
    }
    b
}

fn has_breakables(b: &Builder) -> bool {
    b.surfaces.iter().any(|s| s.2 & SURFACE_BREAKABLE != 0)
}

fn bsps() -> Vec<Builder> {
    let mut rng = Rng(0x51ed_270b_a3c4_9f17);
    let mut out = vec![
        synth::wall(0),
        synth::wall(2),
        synth::wall(8),
        two_sided(false),
        two_sided(true),
    ];
    out.extend((0..96).map(|case| synth::random(&mut rng, 1 + case % 6)));
    out
}

#[test]
fn a_retail_bsp_answers_the_same_through_the_block() {
    let mut rng = Rng(0x0dd5_eed5_7a11_c0de);
    let masks = mask_only();
    let (mut hits, mut answered) = (0, 0);
    for (case, b) in bsps().iter().enumerate() {
        if has_breakables(b) {
            let img = image(b);
            let wide = guest(&img, MAP_BUDGET).wide(&img).unwrap();
            let refused = Bsp::from_wide(&wide, &CONSTS, None).unwrap_err();
            assert_eq!((refused.record, refused.field), ("surface", "breakable"), "{case}");
        }
        let b = &without_breakables(b);
        let img = image(b);
        let retail = guest(&img, MAP_BUDGET);
        let scalar = guest(&img, 0);
        let wide = through_block(&img);
        assert!(wide.is_wide() && !retail.is_wide());
        assert_eq!((wide.addr(), wide.sources().count()), (AT, 0));
        assert!(wide.verify(&masks));
        assert_eq!(&*wide.refs, &*retail.refs, "{case}: rows and pick flags recomputed alike");
        assert_eq!(wide.projection, retail.projection);
        for s in 0..retail.surfaces.len() as u32 {
            assert_eq!(
                wide.read_surface_ring(&masks, s),
                retail.read_surface_ring(&img, s),
                "{case}: surface {s}"
            );
        }

        let mut rays = vec![
            ([-2.0, 0.0, 0.0], [4.0, 0.0, 0.0]),
            ([2.0, 0.0, 0.0], [-4.0, 0.0, 0.0]),
            ([-2.0, 10.0, 0.0], [4.0, 0.0, 0.0]),
            ([-2.0, 1.5, -2.5], [4.0, 0.0, 0.0]),
        ];
        rays.extend((0..24).map(|_| {
            (
                [rng.eighths(12), rng.eighths(12), rng.eighths(12)],
                [rng.eighths(24), rng.eighths(24), rng.eighths(24)],
            )
        }));
        for (k, (start, delta)) in rays.into_iter().enumerate() {
            let flags = if k < 4 { [0, 1, 2, 4][k] } else { rng.below(32) };
            let mask = if rng.chance(2) { MASK } else { 0 };
            let count = if rng.chance(3) { 3 } else { 0x100 };
            let q = segment(start, delta, flags, mask, count);
            let t1 = 1.0f32.to_bits();
            let want = retail.vector_test(&img, &q, 0, 0, t1).map(retail_form);
            assert_eq!(scalar.vector_test(&img, &q, 0, 0, t1).map(retail_form), want);
            let got = wide.vector_test(&masks, &q, 0, 0, t1).map(wide_form);
            assert_eq!(got, want, "{case}: {q:?}");
            if let Ok(o) = &got {
                answered += 1;
                hits += usize::from(o.hit.is_some());
            }
            let under = |b: &Bsp, g: &Image| b.vector_test_under(0x1f80, 0x027f, g, &q, 0, 0, t1);
            assert_eq!(
                under(&wide, &masks).map(wide_form),
                under(&retail, &img).map(retail_form),
                "{case}: {q:?} under the guest's state"
            );
            assert_eq!(
                wide.point_result(0, bits(start)).map(point_form),
                retail.point_result(0, bits(start)).map(point_form),
                "{case}: {start:?}"
            );
        }
    }
    assert!(answered > 1000 && hits > 0, "{answered} answered, {hits} hits");
}

#[test]
fn a_wide_bsp_has_no_guest_edges_to_give() {
    let wide = through_block(&image(&synth::wall(0)));
    assert_eq!(wide.wide(&mask_only()), Err(crate::Bail::Data));
    assert_eq!(wide.header(), &[0; HEADER_WORDS]);
}

#[test]
fn the_record_is_checked_before_it_is_built() {
    let img = image(&two_sided(false));
    let wide = guest(&img, MAP_BUDGET).wide(&img).unwrap();
    let mut bad = wide.clone();
    bad.surfaces[0].packed_ring = 0;
    assert_eq!(
        Bsp::from_wide(&bad, &CONSTS, None).unwrap_err().to_string(),
        "geo: surface: packed ring 0"
    );
    let mut short = wide.clone();
    short.axis.pop();
    assert_eq!(
        Bsp::from_wide(&short, &CONSTS, None).unwrap_err().to_string(),
        "geo: bsp: axis 0"
    );
    // Surface 0 is breakable: a wide BSP has no breakable mask for it.
    assert_eq!(
        Bsp::from_wide(&wide, &CONSTS, None).unwrap_err().to_string(),
        "geo: surface: breakable 0"
    );
    // A row the record holds is not trusted: it is the image's.
    let mut stale = wide;
    stale.surfaces[0].flags &= !SURFACE_BREAKABLE;
    stale.refs[0].row ^= 1;
    let built = Bsp::from_wide(&stale, &CONSTS, None).unwrap();
    assert_eq!(built.refs[0], guest(&img, MAP_BUDGET).refs[0]);
    assert_eq!(built.addr(), 0);
}

/// Planes, surfaces, leaves, references, edges and vertices: each past
/// its retail cap (32,767 planes and surfaces a flagged `u16` names,
/// 65,535 in a plain one).
const PLANES: u32 = 40_000;
const SURFACES: u32 = 70_001;
const LEAVES: u32 = 70_000;
const REFS: u32 = 65_541;
const EDGES: u32 = 70_000;
const VERTICES: u32 = 70_000;
/// The wall's plane.
const WALL: u32 = PLANES - 1;
/// The one reference the wall's leaves name.
const REF: u32 = REFS - 1;
/// The two-sided leaves behind and in front of the wall.
const BACK: u32 = LEAVES - 2;
const FRONT: u32 = LEAVES - 1;
/// The surfaces the 2D node splits the wall into: `y < 0`, `y >= 0`.
const LOW: u32 = 65_536;
const HIGH: u32 = SURFACES - 1;
/// The first edge and vertex of `LOW`'s ring; `HIGH`'s follow.
const FIRST_EDGE: u32 = 65_536;

const LIMITS: GeoLimits = GeoLimits {
    surfaces: 0x2_0000,
    planes: 0x1_0000,
    edges: 0x2_0000,
    vertices: 0x2_0000,
    ..RETAIL
};

/// A wall on `x = 0` between two two-sided leaves, split by a 2D node
/// into two surfaces, with every id the query writes past the retail caps.
fn past_caps() -> WideBsp {
    let x0 = [1.0f32.to_bits(), 0, 0, 0];
    let leaf = Leaf {
        flags: 1 | ((REF >> 16) as u8) << 1,
        ref_count: 1,
        first_low: REF as u16,
    };
    let mut leaves = vec![Leaf::default(); LEAVES as usize];
    leaves[BACK as usize] = leaf;
    leaves[FRONT as usize] = leaf;
    let mut refs = vec![Ref::default(); REFS as usize];
    refs[REF as usize] = Ref {
        plane: WALL,
        node: 0,
        flip: 1,
        ..Ref::default()
    };
    let none = Surface {
        ring: NONE,
        ring_len: 0,
        packed_ring: NONE,
        ..Surface::default()
    };
    let mut surfaces = vec![none; SURFACES as usize];
    let mut rings = Vec::new();
    let no_edge = WideEdge {
        vertex: [NONE; 2],
        edge: [NONE; 2],
        surface: [NONE; 2],
    };
    let mut edges = vec![no_edge; EDGES as usize];
    let mut vertices = vec![
        WideVertex {
            point: [0; 3],
            edge: NONE,
        };
        VERTICES as usize
    ];
    for (k, (s, material)) in [(LOW, 5u16), (HIGH, 6)].into_iter().enumerate() {
        let e0 = FIRST_EDGE + 4 * k as u32;
        surfaces[s as usize] = Surface {
            plane: WALL,
            first_edge: e0,
            material,
            flip: 1,
            ring: rings.len() as u32,
            ring_len: 4,
            ..none
        };
        for i in 0..4u32 {
            let next = (i + 1) % 4;
            let [a, b] = [i, next].map(|j| bits(SQUARE[j as usize]));
            rings.push(RingEdge { a, b });
            edges[(e0 + i) as usize] = WideEdge {
                vertex: [e0 + i, e0 + next],
                edge: [e0 + next, NONE],
                surface: [s, NONE],
            };
            vertices[(e0 + i) as usize] = WideVertex { point: a, edge: e0 + i };
        }
    }
    WideBsp {
        nodes: vec![Node {
            plane: x0,
            child: [LEAF | BACK, LEAF | FRONT],
            plane_index: WALL,
            bad: 0,
            reserved: [0; 3],
        }],
        planes: vec![x0; PLANES as usize],
        axis: vec![0; PLANES as usize],
        leaves,
        refs,
        nodes_2d: vec![Node2d {
            a: 1.0f32.to_bits(),
            b: 0,
            d: 0,
            child: [SURFACE | LOW, SURFACE | HIGH],
        }],
        surfaces,
        rings,
        edges,
        vertices,
    }
}

#[test]
fn a_bsp_past_every_retail_cap_answers_with_its_ids() {
    let record = past_caps();
    let block = encode_collision(&[record.clone()]);
    assert_eq!(refusal_field(&block, &RETAIL), "surfaces");
    let decoded = decode_collision(&block, &LIMITS).unwrap();
    assert_eq!(decoded, [record]);

    const NAME: u32 = 0x0040_0000;
    let mut level = WideLevel::new();
    assert_eq!(level.add_block(&block, &LIMITS, &CONSTS, &[NAME]), Ok(0));
    let (id, bsp) = level.named(NAME).unwrap();
    assert_eq!(id, 0);
    assert!(bsp.is_wide());

    let masks = mask_only();
    let t1 = 1.0f32.to_bits();
    let cases = [
        ([-2.0, 1.0, 1.0], 0, FRONT, HIGH, 6),
        ([-2.0, -1.0, -1.0], 0, FRONT, LOW, 5),
        // Under bit 0 the lookup takes the leaf before the wall.
        ([-2.0, 1.0, -1.0], 1, BACK, HIGH, 6),
    ];
    let mut hits = WideHits::new();
    const RECORD: u32 = 0x00d0_0000;
    for (tick, (start, flags, leaf, surface, material)) in cases.into_iter().enumerate() {
        let tick = 100 + tick as u32;
        let q = segment(start, [4.0, 0.0, 0.0], flags, 0, 0x100);
        let out = bsp.vector_test(&masks, &q, 0, 0, t1).unwrap();
        let h = out.hit.expect("the wall is hit");
        assert_eq!(h.fraction, 0.5f32.to_bits());
        assert_eq!((h.leaf, h.surface, h.material), (leaf, surface, material));
        assert_eq!((h.crossed, h.surface_plane, h.flip, h.plane), (WALL, WALL, true, 0));
        assert_eq!(out.leaves, [BACK]);
        // The guest's words cannot hold these ids.
        assert_eq!(boundary::plane_word(h.surface_plane, h.flip), Err(crate::Bail::Narrow));
        assert_eq!(boundary::child_word(SURFACE | h.surface), Err(crate::Bail::Narrow));

        hits.insert(WideHit::new(id, &h, RECORD, tick));
        assert_eq!(hits.surface(RECORD, tick), Some((id, SurfaceId::new(surface))));
        assert_eq!(
            hits.get(RECORD, tick).map(|w| w.leaf),
            Some(LeafId::new(leaf))
        );
        assert_eq!(
            hits.plane(&level, RECORD, tick),
            Some(WidePlane {
                id: PlaneId::new(WALL),
                plane: [1.0f32.to_bits(), 0, 0, 0],
                flip: true,
            })
        );
        assert_eq!(hits.surface(RECORD, tick + 1), None);
        assert_eq!(hits.surface(RECORD + 4, tick), None);
    }
    // Each tick's hit stays until the tick is cleared.
    assert_eq!(hits.len(), 3);
    hits.clear(102);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits.surface(RECORD, 102), Some((id, SurfaceId::new(HIGH))));

    // The point walk names leaves past 65,535.
    assert_eq!(bsp.point_to_leaf(0, bits([1.0, 0.0, 0.0])), Ok(FRONT));
    assert_eq!(bsp.point_to_leaf(0, bits([-1.0, 0.0, 0.0])), Ok(BACK));
    // And a ring past 65,535 edges is read whole.
    let ring = bsp.read_surface_ring(&masks, HIGH).unwrap();
    assert_eq!(ring.len(), 4);
    assert_eq!(ring[0].a, bits(SQUARE[0]));
}

fn refusal_field(block: &[u8], limits: &GeoLimits) -> &'static str {
    decode_collision(block, limits).unwrap_err().field
}

/// The volume search over the wall past every cap lists its 32-bit ids:
/// a sphere on `HIGH`'s corner `(0, 4, 4)` meets that corner's vertex,
/// the two edges through it and the surface, from both leaves; the
/// object locator's mode stops at the first leaf.
#[test]
fn a_volume_search_past_every_retail_cap_lists_its_ids() {
    use crate::bsp::volume::{Found, Mode};
    use crate::wide_level::WideEdges;
    let record = past_caps();
    let block = encode_collision(&[record.clone()]);
    let mut level = WideLevel::new();
    assert_eq!(level.add_block(&block, &LIMITS, &CONSTS, &[]), Ok(0));
    let bsp = level.bsp(0).unwrap();
    let kept = level.edges(0).unwrap();
    assert_eq!(
        **kept,
        WideEdges {
            edges: record.edges.clone(),
            vertices: record.vertices.clone(),
        }
    );
    let center = bits([0.0, 4.0, 4.0]);
    let radius = 0.5f32.to_bits();
    let search = |mode| {
        let mut fp = Fp::for_guest(0x1f80);
        bsp.volume_search(&kept.edges, &kept.vertices, &mut fp, center, radius, mode)
    };
    let all = search(Mode::All).unwrap();
    assert_eq!(
        all,
        Found {
            surfaces: vec![HIGH],
            edges: vec![FIRST_EDGE + 5, FIRST_EDGE + 6],
            vertices: vec![FIRST_EDGE + 6],
            leaves: vec![BACK, FRONT],
        }
    );
    assert!(all.any());
    let first = search(Mode::FirstLeaf).unwrap();
    assert_eq!((first.any(), first.leaves), (false, vec![BACK]));
    let leaves = search(Mode::AllLeaves).unwrap();
    assert_eq!((leaves.any(), leaves.leaves), (false, vec![BACK, FRONT]));

    // Off the wall's plane by more than the radius: one leaf, no surface.
    let mut fp = Fp::for_guest(0x1f80);
    let away = bsp
        .volume_search(&kept.edges, &kept.vertices, &mut fp, bits([2.0, 4.0, 4.0]), radius, Mode::All)
        .unwrap();
    assert_eq!((away.any(), away.leaves), (false, vec![FRONT]));

    // Without its edges the BSP cannot be searched: a ring id is out of range.
    let mut fp = Fp::for_guest(0x1f80);
    assert_eq!(
        bsp.volume_search(&[], &[], &mut fp, center, radius, Mode::All),
        Err(crate::Bail::Data)
    );
}
