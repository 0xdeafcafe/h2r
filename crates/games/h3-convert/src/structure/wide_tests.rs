//! A level past one retail section per cluster, written wide
//! (docs/games/h3/geometry.md, "Wide levels"): synthetic sections, then
//! the invented structure with a second section on its cluster.

use super::*;
use crate::tests::{above_origin, child, child_opt, halo2_globals, invented};

/// A unit quad at `x` of two triangles drawn with `material`.
fn quad(x: f32, material: u16) -> Section {
    let vertex = |p: [f32; 3]| Vertex {
        position: p,
        frame: [0; 3],
        texcoord: [0.0; 2],
        lightmap: [0.0; 2],
        incident: 0,
    };
    Section {
        page: None,
        vertices: vec![
            vertex([x, 0.0, 0.0]),
            vertex([x + 1.0, 0.0, 0.0]),
            vertex([x + 1.0, 1.0, 0.0]),
            vertex([x, 1.0, 0.0]),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        parts: vec![Part {
            material,
            first: 0,
            count: 6,
        }],
    }
}

fn opaque(_: u16) -> u16 {
    PART_KIND
}

#[test]
fn a_cluster_s_pieces_join_into_one_section_with_u32_ranges() {
    let (a, b) = (quad(0.0, 0), quad(10.0, 1));
    let c = cluster(&[&a, &b], opaque).unwrap();
    let w = &c.wide;
    assert_eq!(w.vertex_count, 8);
    assert_eq!(w.indices, [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]);
    let ranges: Vec<_> = w.parts.iter().map(|p| (p.material, p.first_index, p.index_count, p.first_subpart)).collect();
    assert_eq!(ranges, [(0, 0, 6, 0), (1, 6, 6, 1)]);
    let subparts: Vec<_> = w.subparts.iter().map(|s| (s.first_index, s.index_count, s.part)).collect();
    assert_eq!(subparts, [(0, 6, 0), (6, 6, 1)]);
    assert!(w.parts.iter().all(|p| p.raw[PART_RANGES].iter().all(|&b| b == 0)), "the u32 fields carry the ranges");
    assert_eq!(w.opaque_vertices, 8);
    for s in &w.streams {
        assert_eq!(s.data.len(), 8 * usize::from(s.stride), "stream {}", s.slot);
    }
    let triangles: Vec<_> = w.parts.iter().flat_map(|p| w.part_triangles(p).unwrap()).collect();
    assert_eq!(triangles.len(), 4);

    // The proxy: one box a part, over the part's own box.
    let p = &c.proxy;
    assert_eq!((p.vertices.len(), p.indices.len()), (16, 72));
    let parts: Vec<_> = p.parts.iter().map(|q| (q.material, q.first, q.count)).collect();
    assert_eq!(parts, [(0, 0, 36), (1, 36, 36)]);
    assert_eq!(h1s::part_sphere(p, &p.parts[1]).2, h1s::part_sphere(&b, &b.parts[0]).2);
}

/// Quads one after the other from `x`, `n` of them, each a part of its own
/// drawn with `material(i)`.
fn row(x: f32, n: u16, material: impl Fn(u16) -> u16) -> Section {
    let mut out = Section::default();
    for i in 0..n {
        let q = quad(x + 2.0 * f32::from(i), material(i));
        let (base, first) = (out.vertices.len() as u16, out.indices.len() as u16);
        out.vertices.extend(q.vertices);
        out.indices.extend(q.indices.iter().map(|v| base + v));
        out.parts.push(Part { material: q.parts[0].material, first, count: 6 });
    }
    out
}

// The clusters of nearly every Halo 3 campaign level: 257 to 1,585 parts,
// of at most 169 materials.
#[test]
fn a_cluster_past_256_parts_joins_those_of_one_material_and_keeps_every_triangle() {
    let (a, b) = (row(0.0, 200, |i| i % 7), row(1000.0, 200, |i| i % 11));
    let c = cluster(&[&a, &b], opaque).unwrap();
    let w = &c.wide;
    assert_eq!((w.parts.len(), w.subparts.len(), c.proxy.parts.len()), (256, 256, 256));
    assert_eq!(w.vertex_count, 1600);

    // Every triangle once, still drawn with its own material.
    let mut want: Vec<(u16, [u32; 3])> = Vec::new();
    for (s, base) in [(&a, 0), (&b, 800)] {
        for p in &s.parts {
            let run = &s.indices[usize::from(p.first)..usize::from(p.first + p.count)];
            want.extend(run.chunks(3).map(|t| (p.material, [t[0], t[1], t[2]].map(|v| base + u32::from(v)))));
        }
    }
    let mut got: Vec<(u16, [u32; 3])> = Vec::new();
    let mut next = 0;
    for (n, p) in w.parts.iter().enumerate() {
        assert_eq!((p.first_index, p.first_subpart, p.subpart_count), (next, n as u32, 1), "the parts tile the indices");
        next += p.index_count;
        let s = w.subparts[n];
        assert_eq!((s.first_index, s.index_count, s.part), (p.first_index, p.index_count, n as u32));
        let run = &w.indices[p.first_index as usize..next as usize];
        got.extend(run.chunks(3).map(|t| (p.material, [t[0], t[1], t[2]])));

        // The record's box holds what the part draws, and the guest's
        // table keys the part by the same box.
        let f = |at: usize| f32::from_le_bytes(p.raw[at..at + 4].try_into().unwrap());
        let held: [f32; 6] = std::array::from_fn(|k| f(PART_BOX.start + 4 * k));
        let position = |v: u32| if v < 800 { a.vertices[v as usize].position } else { b.vertices[v as usize - 800].position };
        assert_eq!(held, h1s::bounds(run.iter().map(|&v| position(v))));
        assert_eq!(held, h1s::part_sphere(&c.proxy, &c.proxy.parts[n]).2);
        assert_eq!(c.proxy.parts[n].material, p.material);
        let centre: [f32; 3] = std::array::from_fn(|k| f(PART_CENTRE.start + 4 * k));
        let reach = run.iter().map(|&v| (0..3).map(|k| (position(v)[k] - centre[k]).powi(2)).sum::<f32>().sqrt());
        assert!((f(PART_RADIUS.start) - reach.fold(0.001, f32::max)).abs() < 1e-3);
    }
    assert_eq!(next as usize, w.indices.len());
    want.sort_unstable();
    got.sort_unstable();
    assert_eq!(got, want);

    // The guest's table and the wide section name the same parts.
    let e = cut(&c.proxy, w, opaque).unwrap().unwrap();
    let table: Vec<[u8; 16]> = e.resources.iter().map(|r| r.encode()).collect();
    let section = decode_section(loaded(e.block.clone(), &table).unwrap(), &STRUCTURE_SECTION, Some(0)).unwrap();
    assert_eq!(section.parts.len(), 256);
}

#[test]
fn a_cluster_of_256_parts_is_written_as_it_is() {
    let (a, b) = (row(0.0, 128, |_| 0), row(1000.0, 128, |_| 0));
    let c = cluster(&[&a, &b], opaque).unwrap();
    assert_eq!(c.wide.parts.len(), 256);
    assert!(c.wide.parts.iter().all(|p| p.index_count == 6));
}

#[test]
fn a_cluster_of_more_than_256_materials_is_refused_by_their_count() {
    let (a, b) = (row(0.0, 200, |i| i), row(1000.0, 200, |i| 100 + i));
    let e = cluster(&[&a, &b], opaque).unwrap_err();
    assert_eq!(e, "it draws 300 different materials, and the game can draw at most 256 in one part of a level");
}

#[test]
fn pieces_on_two_lightmap_pages_are_refused() {
    let a = quad(0.0, 0);
    let mut b = quad(1.0, 0);
    b.page = Some(1);
    let e = cluster(&[&a, &b], opaque).unwrap_err();
    assert!(e.contains("lightmap pages None and Some(1)"), "{e}");
}

#[test]
fn a_cluster_with_no_triangles_is_none_and_keeps_its_empty_block() {
    let empty = Section::default();
    let parts = [(0, Section::default())];
    let pieces = pieces(&empty, &parts, 0);
    assert!(pieces.is_empty(), "a piece with no triangles is left out");
    let c = cluster(&pieces, opaque).unwrap();
    assert!(c.wide.is_empty());
    assert_eq!(cut(&c.proxy, &c.wide, opaque), Ok(None));
}

#[test]
fn the_pieces_of_a_cluster_are_its_first_then_its_overflow_in_order() {
    let (a, b, c) = (quad(0.0, 0), quad(1.0, 1), quad(2.0, 2));
    let overflow = [(1, b.clone()), (0, c.clone()), (0, b.clone())];
    let got = pieces(&a, &overflow, 0);
    assert_eq!(got, [&a, &c, &b]);
}

#[test]
fn the_guest_part_table_holds_every_part_and_no_geometry() {
    let (a, b) = (quad(0.0, 0), quad(10.0, 1));
    let c = cluster(&[&a, &b], opaque).unwrap();
    let e = cut(&c.proxy, &c.wide, opaque).unwrap().unwrap();
    assert!(e.resources.iter().all(|r| r.kind != ResourceKind::VertexBuffer));
    assert!(
        e.resources
            .iter()
            .all(|r| !(r.kind == ResourceKind::Block && DROPPED_BLOCKS.contains(&r.field_offset)))
    );
    let table: Vec<[u8; 16]> = e.resources.iter().map(|r| r.encode()).collect();
    let section = decode_section(loaded(e.block.clone(), &table).unwrap(), &STRUCTURE_SECTION, Some(0)).unwrap();
    assert_eq!(section.parts.len(), 2);
    assert!(section.subparts.is_empty() && section.indices.is_empty());
    for (p, w) in section.parts.iter().zip(&c.wide.parts) {
        assert_eq!((p.first_index, p.index_count, p.first_subpart, p.subpart_count), (0, 0, 0, 0));
        assert_eq!(p.raw[..PART_RANGES.start], w.raw[..PART_RANGES.start], "kind, flags, material");
        assert_eq!(p.raw[PART_RANGES.end..], w.raw[PART_RANGES.end..], "the part's own sphere and box");
    }
}

#[test]
fn the_limits_grow_past_retail_only_as_far_as_a_section_needs() {
    let mut big = WideSection::none();
    big.vertex_count = 0x2_0000;
    big.indices = vec![0; 0x1_8000];
    let l = limits(&[WideSection::none(), big]);
    assert_eq!((l.section_vertices, l.section_indices, l.section_parts), (0x2_0000, 0x1_8000, 256));
    assert_eq!(l.surfaces, GeoLimits::RETAIL.surfaces);
    let l = limits(&[WideSection::none()]);
    assert_eq!((l.section_vertices, l.section_indices), (GeoLimits::RETAIL.section_vertices, GeoLimits::RETAIL.section_indices));
}

/// The invented structure with a second section on its one cluster: the
/// `sbsp` keeps the cluster's part table with no geometry and empty leaf
/// runs, the `wgeo` tag names the structure slot and holds the cluster's
/// one section (both pieces) and the definition's none, and the store
/// takes three tags.
#[test]
fn a_level_with_overflow_is_written_wide() {
    let mut c = invented(above_origin());
    let first = c.sections[0].clone();
    c.overflow.push((0, first.clone()));
    c.structure_slot = 3;
    let w = c.written(&halo2_globals()).unwrap();
    let id = w.wgeo.expect("a wgeo tag");

    let read = crate::readback::cluster_section(&w, 0).unwrap();
    let triangles: usize = read.iter().map(|p| p.triangles.len()).sum();
    assert_eq!(triangles, 2 * first.indices.len() / 3, "both pieces draw");

    let clusters = child(&w.root, 0x9c);
    let u16_at = |o: usize| u16::from_le_bytes([clusters.bytes[o], clusters.bytes[o + 1]]);
    for o in ZEROED_INFO {
        assert_eq!(u16_at(o), 0, "cluster info +{o:#x}");
    }
    assert_eq!(usize::from(u16_at(4)), 2 * first.parts.len(), "the part count stays");
    let leaves = child(&w.root, 0x2c);
    assert!(leaves.bytes.chunks_exact(8).all(|l| l[2..].iter().all(|&b| b == 0)));
    assert!(child_opt(&w.root, 0x4c).is_none());

    let block = match w.set.tag(id).map(|t| &t.payload) {
        Some(TagPayload::Built(b)) => b,
        _ => panic!("no wgeo payload"),
    };
    let root = wgeo::Root::decode(&block.bytes).unwrap();
    assert_eq!(root.structure, 3);
    assert_eq!(root.section_count as usize, c.sections.len() + c.definitions.len());

    let built = c.to_store(&halo2_globals()).unwrap();
    assert_eq!(built.len(), 3);
    assert_eq!(built[2].tag.key.group, FourCC(wgeo::GROUP));
    assert_eq!(built[2].tag.key.path, c.sbsp.path);
}

#[test]
fn a_level_inside_retail_caps_stays_in_retail_form() {
    let c = invented(above_origin());
    assert!(!c.is_wide());
    assert!(c.written(&halo2_globals()).unwrap().wgeo.is_none());
    assert_eq!(c.to_store(&halo2_globals()).unwrap().len(), 2);
}

#[test]
fn an_overflow_section_naming_no_cluster_is_refused() {
    let mut c = invented(above_origin());
    c.overflow.push((5, c.sections[0].clone()));
    let e = c.written(&halo2_globals()).err().expect("refused").to_string();
    assert!(e.contains("a section names cluster 5 of 1"), "{e}");
}
