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

#[test]
fn a_cluster_past_256_parts_is_refused_by_its_count_and_never_split() {
    let mut a = quad(0.0, 0);
    a.parts = (0..200).map(|_| Part { material: 0, first: 0, count: 6 }).collect();
    let b = a.clone();
    let e = cluster(&[&a, &b], opaque).unwrap_err();
    assert!(e.starts_with("400 parts, past the 256"), "{e}");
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
