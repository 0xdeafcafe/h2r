//! The collision block on hand-built BSPs: a round trip, and the
//! refusals of a truncated, oversized, over-limit or inconsistent block.
use super::*;
use crate::synth::{self, Builder, CONSTS, Image, Rng};
use crate::world::MAP_BUDGET;

const AT: u32 = 0x1000;
const RETAIL: GeoLimits = GeoLimits::RETAIL;

const SQUARE: [[f32; 3]; 4] = [
    [0.0, -4.0, -4.0],
    [0.0, 4.0, -4.0],
    [0.0, 4.0, 4.0],
    [0.0, -4.0, 4.0],
];

fn image(b: &Builder) -> Image {
    let mut img = Image::new(0, AT as usize + b.size() as usize + 0x100);
    b.write(AT, |a, d| img.put(a, d));
    img
}

/// The guest decode, with every ring cached (`MAP_BUDGET`) or none (0).
fn guest(img: &Image, ring_bytes: u64) -> Bsp {
    let header = Bsp::read_header(img, AT).unwrap();
    Bsp::decode_with_ring_limit(img, AT, header, &CONSTS, ring_bytes).unwrap()
}

/// A wall on `x = 0` over a floor node: one flipped reference, its ring
/// stored reversed, and a second plane only a node names.
fn wall() -> Builder {
    let mut b = Builder::default();
    b.planes.push([1.0, 0.0, 0.0, 0.0]);
    b.planes.push([0.0, 0.0, 1.0, -8.0]);
    b.nodes.push((0, synth::leaf(0), synth::node(1)));
    b.nodes.push((1, synth::SOLID, synth::leaf(1)));
    b.leaves.push((0, 1, 0));
    b.leaves.push((0, 0, 0));
    b.refs.push((0x8000, synth::surface(0)));
    let ring = b.ring(0, &SQUARE, true);
    b.surfaces.push((0x8000, ring, 8, 0xff, 7));
    b
}

/// The structure's BSP and three instance definitions': the wall, two
/// random BSPs and an empty one.
fn builders() -> Vec<Builder> {
    let mut rng = Rng(0x7a3c_51e9);
    vec![
        wall(),
        synth::random(&mut rng, 3),
        Builder::default(),
        synth::random(&mut rng, 4),
    ]
}

/// Each builder's BSP as the block holds it, checked against the guest
/// decode it came from.
fn set() -> Vec<WideBsp> {
    builders()
        .iter()
        .map(|b| {
            let img = image(b);
            let bsp = guest(&img, MAP_BUDGET);
            let wide = bsp.wide(&img).unwrap();
            // The scalar decode reads the same rings from the guest.
            assert_eq!(guest(&img, 0).wide(&img).unwrap(), wide);
            assert_eq!(wide.nodes, &*bsp.nodes);
            assert_eq!(wide.planes, &*bsp.planes);
            assert_eq!(wide.axis, &*bsp.axis);
            assert_eq!(wide.leaves, &*bsp.leaves);
            assert_eq!(wide.refs, &*bsp.refs);
            assert_eq!(wide.nodes_2d, &*bsp.nodes_2d);
            assert_eq!(wide.surfaces.len(), bsp.surfaces.len());
            for (i, s) in wide.surfaces.iter().enumerate() {
                match bsp.read_surface_ring(&img, i as u32) {
                    Ok(ring) => {
                        assert_eq!(&wide.rings[s.ring as usize..][..s.ring_len as usize], ring);
                    }
                    Err(_) => assert_eq!((s.ring, s.ring_len), (NONE, 0)),
                }
                assert_eq!(s.packed_ring, NONE);
            }
            let edges: Vec<WideEdge> = b
                .edges
                .iter()
                .map(|e| WideEdge {
                    vertex: [e[0], e[1]].map(widen_u16),
                    edge: [e[2], e[3]].map(widen_u16),
                    surface: [e[4], e[5]].map(widen_u16),
                })
                .collect();
            assert_eq!(wide.edges, edges);
            let points: Vec<[u32; 3]> = b.vertices.iter().map(|v| v.map(f32::to_bits)).collect();
            assert_eq!(wide.vertices.iter().map(|v| v.point).collect::<Vec<_>>(), points);
            wide
        })
        .collect()
}

fn refusal(block: &[u8], limits: &GeoLimits) -> String {
    decode_collision(block, limits).unwrap_err().to_string()
}

#[test]
fn a_bsp_set_round_trips() {
    let bsps = set();
    assert!(bsps[0].surfaces[0].flipped() && bsps[0].rings.len() == 4);
    let block = encode_collision(&bsps);
    assert_eq!(&block[..8], MAGIC);
    assert_eq!(decode_collision(&block, &RETAIL), Ok(bsps.clone()));
    // Position-independent: the same bytes elsewhere read the same.
    let mut file = vec![0xcc; 13];
    file.extend_from_slice(&block);
    assert_eq!(decode_collision(&file[13..], &RETAIL), Ok(bsps));
    assert_eq!(decode_collision(&encode_collision(&[]), &RETAIL), Ok(Vec::new()));
}

#[test]
fn a_truncated_block_is_refused() {
    let block = encode_collision(&set());
    for cut in 0..block.len() {
        assert!(decode_collision(&block[..cut], &RETAIL).is_err(), "cut at {cut}");
    }
    assert_eq!(refusal(&block[..4], &RETAIL), "geo: collision: length 4");
    assert_eq!(refusal(&block[..HEAD], &RETAIL), "geo: collision: bsp count 4");
    let e = decode_collision(&block[..block.len() - 1], &RETAIL).unwrap_err();
    assert_eq!((e.record, e.field, e.value), ("bsp", "vertices end", block.len() as u64));
}

#[test]
fn an_oversized_count_or_offset_is_refused() {
    let block = encode_collision(&set());
    let len = block.len() as u32;
    let put = |at: usize, v: u32| {
        let mut b = block.clone();
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        b
    };
    // A BSP count past the end, with no huge allocation first.
    assert_eq!(
        refusal(&put(8, u32::MAX), &RETAIL),
        "geo: collision: bsp count 4294967295"
    );
    // The second BSP's offset: past the end, off the alignment, or in the
    // table.
    let offset = HEAD + ENTRY;
    let past = (len + 64).next_multiple_of(ALIGN as u32);
    assert_eq!(refusal(&put(offset, past), &RETAIL), format!("geo: bsp: offset {past}"));
    let first = word(&block, HEAD);
    assert_eq!(
        refusal(&put(offset, first + 4), &RETAIL),
        format!("geo: bsp: offset {}", first + 4)
    );
    assert_eq!(refusal(&put(offset, 0), &RETAIL), "geo: bsp: offset 0");
    // A count that runs past the end.
    let e = decode_collision(&put(HEAD + 4, 0x40_0000), &RETAIL).unwrap_err();
    assert_eq!(
        (e.record, e.field, e.value),
        ("bsp", "nodes end", u64::from(first) + 32 * 0x40_0000)
    );
    // Past the decoded layout's 23-bit node and leaf indices.
    assert_eq!(
        refusal(&put(HEAD + 4, LEAF + 1), &RETAIL),
        format!("geo: bsp: nodes {}", LEAF + 1)
    );
    assert_eq!(
        refusal(&put(HEAD + 12, LEAF), &RETAIL),
        format!("geo: bsp: leaves {LEAF}")
    );
}

#[test]
fn a_bsp_past_the_limits_is_refused() {
    let bsps = set();
    let block = encode_collision(&bsps);
    let most = |f: fn(&WideBsp) -> usize| bsps.iter().map(f).max().unwrap() as u32;
    let surfaces = most(|b| b.surfaces.len());
    let planes = most(|b| b.planes.len());
    let edges = most(|b| b.edges.len());
    let vertices = most(|b| b.vertices.len());
    let exact = GeoLimits {
        surfaces,
        planes,
        edges,
        vertices,
        ..RETAIL
    };
    assert_eq!(decode_collision(&block, &exact), Ok(bsps.clone()));
    for (limits, field, value) in [
        (GeoLimits { surfaces: surfaces - 1, ..exact }, "surfaces", surfaces),
        (GeoLimits { planes: planes - 1, ..exact }, "planes", planes),
        (GeoLimits { edges: edges - 1, ..exact }, "edges", edges),
        (GeoLimits { vertices: vertices - 1, ..exact }, "vertices", vertices),
    ] {
        assert_eq!(
            decode_collision(&block, &limits),
            Err(Narrow {
                record: "bsp",
                field,
                value: value.into(),
            })
        );
    }

    // Past retail's surfaces: refused under the retail limits, read under
    // a wide level's.
    let mut big = bsps[0].clone();
    let surface = big.surfaces[0];
    big.surfaces.resize(0x8001, surface);
    let block = encode_collision(&[big.clone()]);
    assert_eq!(refusal(&block, &RETAIL), "geo: bsp: surfaces 32769");
    let wide = GeoLimits {
        surfaces: 0x1_0000,
        ..RETAIL
    };
    assert_eq!(decode_collision(&block, &wide), Ok(vec![big]));
}

#[test]
fn a_record_the_decoder_would_not_make_is_refused() {
    let bsps = set();
    let cases: [(fn(&mut WideBsp), &str); 9] = [
        (|b| b.nodes[0].plane[3] ^= 1, "geo: node: plane 0"),
        (|b| b.nodes[0].bad ^= BAD_CHILD[0], "geo: node: bad 2"),
        (|b| b.axis[1] = 3, "geo: plane: axis 1"),
        (|b| b.refs[0].row = 7, "geo: reference: row 7"),
        (|b| b.refs[0].flip = 2, "geo: reference: flip 2"),
        (|b| b.surfaces[0].ring = 1, "geo: surface: ring 1"),
        (|b| b.surfaces[0].packed_ring = 0, "geo: surface: packed ring 0"),
        (|b| b.edges[2].vertex[1] = 9, "geo: edge: vertex 9"),
        (|b| b.edges[0].surface[0] = 1, "geo: edge: surface 1"),
    ];
    for (edit, want) in cases {
        let mut set = bsps.clone();
        edit(&mut set[0]);
        assert_eq!(refusal(&encode_collision(&set), &RETAIL), want);
    }
    let mut block = encode_collision(&bsps);
    block[0] ^= 1;
    let e = decode_collision(&block, &RETAIL).unwrap_err();
    assert_eq!((e.record, e.field), ("collision", "magic"));
}

#[test]
fn bad_bytes_never_panic() {
    let bsps = set();
    let block = encode_collision(&[bsps[0].clone(), bsps[1].clone()]);
    for i in 0..block.len() {
        for v in [0x00, 0x01, 0x7f, 0x80, 0xff] {
            let mut b = block.clone();
            b[i] = v;
            let _ = decode_collision(&b, &RETAIL);
        }
    }
}

/// The neutral form's leaf keeps its first reference in 23 bits, as the
/// guest's leaf does: one past them is refused by name, the last one
/// reads into the flags byte and the low half.
#[test]
fn a_leaf_first_reference_past_23_bits_is_refused() {
    let leaf = |first_ref| source::WideBsp {
        leaves: vec![source::WideLeaf { flag: 1, ref_count: 1, first_ref }],
        ..source::WideBsp::default()
    };
    let last = source::LEAF_FIRST_LIMIT - 1;
    let wide = WideBsp::from_source(&leaf(last), &CONSTS).unwrap();
    assert_eq!(wide.leaves[0].first(), last);
    assert_eq!(wide.leaves[0].flag(), 1);
    let e = WideBsp::from_source(&leaf(source::LEAF_FIRST_LIMIT), &CONSTS).unwrap_err();
    assert_eq!((e.record, e.field, e.value), ("leaf", "first reference", u64::from(source::LEAF_FIRST_LIMIT)));
    assert_eq!(e.to_string(), format!("geo: leaf: first reference {}", source::LEAF_FIRST_LIMIT));
}
