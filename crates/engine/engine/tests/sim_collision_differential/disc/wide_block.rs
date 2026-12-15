//! The collision block of docs/engine/wide-geometry.md ("The `wgeo` tag")
//! on the retail disc (`H2_DISC`): every structure BSP and every instanced
//! geometry definition's BSP, decoded from the structure's tag bytes
//! (`Bsp::decode`), written as `Bsp::wide` gives it, then as one collision
//! block per structure and read back under `GeoLimits::RETAIL`, gives back
//! every array, and the arrays are the guest decode's. Each BSP read back and
//! built with no guest behind it (`Bsp::from_wide`) answers rays and points
//! as the guest decode does, its hit ids narrowing to the guest's words. No
//! XBE: the projection constants are `synth::CONSTS` for both, so the twin
//! compares the kernels on the disc's geometry, not the image's table.
//!
//! ```sh
//! H2_DISC=/abs/path/halo2.iso cargo xtask test -p engine --features differential \
//!     --test it every_disc_bsp_survives_the_wide_block
//! ```
use super::{SBSP, bsp_headers, for_each_tag};
use sim_collision::bsp::wide::GeoLimits;
use sim_collision::bsp::{
    NONE, SURFACE_BREAKABLE, WideBsp, WideEdge, WideVertex, block, decode_collision, encode_collision,
};
use sim_collision::bsp::boundary;
use sim_collision::synth::{CONSTS, Image, Rng};
use sim_collision::{Bsp, GuestRead, Outcome, Segment};
use std::fmt::Debug;
use tags::geometry::TagView;
use tags::structure::{InstancedGeometryDefinition, instance_definitions};

/// The guest address of `slice`, a part of `view`'s payload.
fn address(view: &TagView<'_>, slice: &[u8]) -> u32 {
    let offset = slice.as_ptr() as usize - view.bytes().as_ptr() as usize;
    view.address() + u32::try_from(offset).unwrap()
}

/// The first element where `a` and `b` differ, named.
fn same<T: PartialEq + Debug>(name: &str, what: &str, a: &[T], b: &[T]) {
    assert_eq!(a.len(), b.len(), "{name}: {what} count");
    if let Some(i) = (0..a.len()).find(|&i| a[i] != b[i]) {
        panic!("{name}: {what} {i}: {:?} against {:?}", a[i], b[i]);
    }
}

/// A guest `u16` index widened: `0xffff` is none.
fn widen(v: u16) -> u32 {
    if v == u16::MAX { NONE } else { u32::from(v) }
}

/// `wide` holds the guest decode's columns, its rings and its widened
/// edge and vertex blocks.
fn is_the_guest_decode(name: &str, memory: &Image, bsp: &Bsp, wide: &WideBsp) {
    same(name, "nodes", &wide.nodes, &bsp.nodes);
    same(name, "planes", &wide.planes, &bsp.planes);
    same(name, "axis", &wide.axis, &bsp.axis);
    same(name, "leaves", &wide.leaves, &bsp.leaves);
    same(name, "references", &wide.refs, &bsp.refs);
    same(name, "2d nodes", &wide.nodes_2d, &bsp.nodes_2d);
    let fields = |s: &sim_collision::bsp::Surface| (s.plane, s.first_edge, s.flags, s.breakable, s.material, s.flip);
    let ours: Vec<_> = wide.surfaces.iter().map(fields).collect();
    let theirs: Vec<_> = bsp.surfaces.iter().map(fields).collect();
    same(name, "surfaces", &ours, &theirs);
    for (i, s) in wide.surfaces.iter().enumerate() {
        match bsp.read_surface_ring(memory, i as u32) {
            Ok(ring) => same(name, "ring", &wide.rings[s.ring as usize..][..s.ring_len as usize], &ring),
            Err(_) => assert_eq!((s.ring, s.ring_len), (NONE, 0), "{name}: surface {i} has no ring"),
        }
    }
    let header = bsp.header();
    let raw = |i: usize| {
        let len = header[2 * i] as usize * block::STRIDE[i] as usize;
        memory.bytes(header[2 * i + 1], len).unwrap()
    };
    let half = |r: &[u8], k: usize| widen(u16::from_le_bytes([r[2 * k], r[2 * k + 1]]));
    let word = |r: &[u8], k: usize| u32::from_le_bytes(r[4 * k..4 * k + 4].try_into().unwrap());
    let edges: Vec<WideEdge> = raw(block::EDGES)
        .chunks_exact(12)
        .map(|r| WideEdge {
            vertex: [half(r, 0), half(r, 1)],
            edge: [half(r, 2), half(r, 3)],
            surface: [half(r, 4), half(r, 5)],
        })
        .collect();
    same(name, "edges", &wide.edges, &edges);
    let vertices: Vec<WideVertex> = raw(block::VERTICES)
        .chunks_exact(16)
        .map(|r| WideVertex {
            point: [word(r, 0), word(r, 1), word(r, 2)],
            edge: word(r, 3),
        })
        .collect();
    same(name, "vertices", &wide.vertices, &vertices);
}

/// Every array of the block's read-back BSP against the one written.
fn reads_back(name: &str, want: &WideBsp, got: &WideBsp) {
    same(name, "nodes", &got.nodes, &want.nodes);
    same(name, "planes", &got.planes, &want.planes);
    same(name, "axis", &got.axis, &want.axis);
    same(name, "leaves", &got.leaves, &want.leaves);
    same(name, "references", &got.refs, &want.refs);
    same(name, "2d nodes", &got.nodes_2d, &want.nodes_2d);
    same(name, "surfaces", &got.surfaces, &want.surfaces);
    same(name, "rings", &got.rings, &want.rings);
    same(name, "edges", &got.edges, &want.edges);
    same(name, "vertices", &got.vertices, &want.vertices);
}

/// Rays and points per BSP the twin asks both builds.
const TWIN_QUERIES: u32 = 96;

/// `wide`, read back from the block and built with no guest, answers as
/// `bsp`, the guest decode: every outcome equal once the guest's plane word
/// and plane address are set aside, the word checked to be the narrowed
/// ids. Rays and points lie in the box of the BSP's vertices. The number
/// answered.
fn answers_alike(name: &str, memory: &Image, bsp: &Bsp, record: &WideBsp, at: u32) -> u64 {
    // A wide BSP holds no breakable surface: one with any is refused by
    // name, and the twin runs on the record with the flag cleared, its
    // hits compared less that flag (the queries pass no breakable mask).
    let breakable = record.surfaces.iter().position(|s| s.flags & SURFACE_BREAKABLE != 0);
    let mut record = record.clone();
    if let Some(i) = breakable {
        let e = Bsp::from_wide(&record, &CONSTS, Some(at)).unwrap_err();
        assert_eq!(e.to_string(), format!("geo: surface: breakable {i}"), "{name}");
        for s in &mut record.surfaces {
            s.flags &= !SURFACE_BREAKABLE;
        }
    }
    let record = &record;
    let wide = Bsp::from_wide(record, &CONSTS, Some(at)).unwrap_or_else(|e| panic!("{name}: {e}"));
    let none = Image::new(0, 0);
    let mut low = [f32::INFINITY; 3];
    let mut high = [f32::NEG_INFINITY; 3];
    for v in &record.vertices {
        for axis in 0..3 {
            let x = f32::from_bits(v.point[axis]);
            if x.is_finite() {
                low[axis] = low[axis].min(x);
                high[axis] = high[axis].max(x);
            }
        }
    }
    if !(0..3).all(|axis| low[axis] <= high[axis]) {
        (low, high) = ([-1.0; 3], [1.0; 3]);
    }
    let mut rng = Rng(u64::from(at) << 1 | 1);
    let point = |rng: &mut Rng| -> [f32; 3] {
        std::array::from_fn(|axis| low[axis] + (high[axis] - low[axis]) * rng.below(1025) as f32 / 1024.0)
    };
    let retail = |mut o: Outcome| {
        if let Some(h) = &mut o.hit {
            assert_eq!(boundary::plane_word(h.surface_plane, h.flip), Ok(h.plane), "{name}");
            (h.plane_addr, h.plane) = (0, 0);
            h.flags &= !SURFACE_BREAKABLE;
        }
        o
    };
    let built = |mut o: Outcome| {
        if let Some(h) = &mut o.hit {
            assert_eq!(h.plane, 0, "{name}: a wide hit has no guest plane word");
            h.plane_addr = 0;
        }
        o
    };
    let mut answered = 0;
    for n in 0..TWIN_QUERIES {
        let start = point(&mut rng);
        let end = point(&mut rng);
        let q = Segment {
            flags: [1, 2, 3, 0, 4][n as usize % 5],
            breakable_count: 0,
            mask: 0,
            start: start.map(f32::to_bits),
            delta: std::array::from_fn(|k| (end[k] - start[k]).to_bits()),
            fraction: 1.0f32.to_bits(),
            listed: 0,
            prev_leaf: NONE,
            prev_kind: 0,
            plane: NONE,
        };
        let t1 = 1.0f32.to_bits();
        let want = bsp.vector_test_under(0x1f80, 0x027f, memory, &q, 0, 0, t1).map(retail);
        let got = wide.vector_test_under(0x1f80, 0x027f, &none, &q, 0, 0, t1).map(built);
        assert_eq!(got, want, "{name}: {q:?}");
        answered += u64::from(got.is_ok());
        let leaf = |b: &Bsp| b.point_result(0, q.start).map(|p| (p.leaf, p.distance, p.x_product));
        assert_eq!(leaf(&wide), leaf(bsp), "{name}: {start:?}");
    }
    answered
}

#[test]
#[ignore = "reads the owner's Halo 2 ISO (H2_DISC)"]
fn every_disc_bsp_survives_the_wide_block() {
    let (mut structures, mut bsps, mut refused, mut bytes, mut answered) = (0u64, 0u64, 0u64, 0u64, 0u64);
    for_each_tag(&[SBSP], |label, _, view, root| {
        assert_eq!(root, view.address(), "{label}: the structure's payload starts at its root");
        let memory = Image {
            base: view.address(),
            bytes: view.bytes().to_vec(),
        };
        // The structure's BSP first, then each definition's in index order.
        let mut headers: Vec<(String, u32)> = bsp_headers(view, SBSP, root)
            .into_iter()
            .enumerate()
            .map(|(i, h)| (format!("{label} structure BSP {i}"), address(view, h)))
            .collect();
        let definitions =
            instance_definitions(view).unwrap_or_else(|e| panic!("{label}: instanced geometry definitions: {e}"));
        for (i, d) in definitions.iter().enumerate() {
            let at = address(view, d) + InstancedGeometryDefinition::COLLISION as u32;
            headers.push((format!("{label} definition {i}"), at));
        }
        let mut set = Vec::new();
        for (name, at) in headers {
            let decoded = Bsp::read_header(&memory, at).and_then(|h| Bsp::decode(&memory, at, h, &CONSTS));
            let bsp = match decoded {
                Ok(bsp) => bsp,
                Err(why) => {
                    eprintln!("{name}: the guest decode refuses it ({why:?})");
                    refused += 1;
                    continue;
                }
            };
            let wide = bsp.wide(&memory).unwrap_or_else(|why| panic!("{name}: {why:?}"));
            is_the_guest_decode(&name, &memory, &bsp, &wide);
            set.push((name, at, bsp, wide));
        }
        let wides: Vec<WideBsp> = set.iter().map(|(.., w)| w.clone()).collect();
        let block = encode_collision(&wides);
        let back = decode_collision(&block, &GeoLimits::RETAIL)
            .unwrap_or_else(|e| panic!("{label}: the collision block reads back: {e}"));
        assert_eq!(back.len(), set.len(), "{label}: BSPs read back");
        for ((name, at, bsp, want), got) in set.iter().zip(&back) {
            reads_back(name, want, got);
            answered += answers_alike(name, &memory, bsp, got, *at);
        }
        structures += 1;
        bsps += set.len() as u64;
        bytes = bytes.max(block.len() as u64);
    });
    eprintln!(
        "{structures} structures, {bsps} BSPs round-tripped, {refused} refused by the guest decode, \
         largest block {bytes} bytes, {answered} twin queries answered alike"
    );
    assert!(bsps > 0, "no BSP on the disc was decoded");
}
