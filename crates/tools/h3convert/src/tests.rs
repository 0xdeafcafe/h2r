//! Unit tests on invented buffers and BSPs; the disc tier reads Guardian
//! from `$H3_ISO` (default `disc/halo3.iso` in the main checkout) and skips
//! without it.

use std::collections::HashMap;
use std::sync::Arc;

use h3map::resource::{ResourceData, Target};
use tags::collision::{Child, Child2d};

use crate::collision::{self, STRIDES};
use crate::geometry::*;
use crate::structure::{self, Placement, pack_normal};

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

fn close3(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|i| close(a[i], b[i]))
}

/// A DHEN3N word: x over 511 in bits 0-9, y and z over 1023 above.
fn pack_dhen3n(v: [f32; 3]) -> u32 {
    let q = |x: f32, scale: f32, mask: u32| ((x * scale).round() as i32 as u32) & mask;
    q(v[0], 511.0, 0x3ff) | q(v[1], 1023.0, 0x7ff) << 10 | q(v[2], 1023.0, 0x7ff) << 21
}

#[test]
fn dhen3n_reads_each_axis_and_sign() {
    for v in [
        [1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
    ] {
        assert!(close3(dhen3n(pack_dhen3n(v)), v), "{v:?}");
    }
    // Words as Xenos packs a down normal, a -y tangent and a -x binormal:
    // -1 is the field's minimum, and x's 0x202 is -510/511.
    assert!(close3(dhen3n(0x8020_0000), [0.0, 0.0, -1.0]));
    assert!(close3(dhen3n(0x0010_0800), [0.0, -1.0, 0.0]));
    assert!(close3(dhen3n(0x0000_0200), [-1.0, 0.0, 0.0]));
    assert!(close3(dhen3n(0x0000_0202), [-510.0 / 511.0, 0.0, 0.0]));
}

#[test]
fn halo2_packing_round_trips_through_the_h1_reader() {
    for v in [
        [1.0, 0.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.6, 0.0, -0.8],
    ] {
        let back = h1convert::structure::Vertex {
            position: [0.0; 3],
            frame: [pack_normal(v); 3],
            texcoord: [0.0; 2],
            lightmap: [0.0; 2],
            incident: 0,
        };
        let u = h3_unpack_h2(back.frame[0]);
        assert!((0..3).all(|i| (u[i] - v[i]).abs() < 3e-3), "{v:?} -> {u:?}");
    }
}

fn h3_unpack_h2(v: u32) -> [f32; 3] {
    let field = |shift: u32, bits: u32| {
        let raw = (v >> shift) & ((1 << bits) - 1);
        let s = ((raw << (32 - bits)) as i32) >> (32 - bits);
        s as f32 / ((1 << (bits - 1)) - 1) as f32
    };
    [field(0, 11), field(11, 11), field(22, 10)]
}

fn world_vertex(p: [f32; 3], uv: [f32; 2]) -> Vec<u8> {
    let mut v = Vec::new();
    for f in p.iter().chain(&uv) {
        v.extend(f.to_be_bytes());
    }
    for n in [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
        v.extend(pack_dhen3n(n).to_be_bytes());
    }
    v
}

#[test]
fn world_vertices_decode_as_floats() {
    let b = VertexBuffer {
        count: 2,
        declaration: DECL_WORLD,
        stride: 32,
        data: [
            world_vertex([1.0, 2.0, 3.0], [0.5, 0.25]),
            world_vertex([-4.0, 5.5, 0.0], [1.0, 0.0]),
        ]
        .concat(),
    };
    let v = decode_vertices(&b, None).unwrap();
    assert_eq!(v.len(), 2);
    assert_eq!(v[0].position, [1.0, 2.0, 3.0]);
    assert_eq!(v[1].texcoord, [1.0, 0.0]);
    assert!(close3(v[0].normal, [0.0, 0.0, 1.0]));
    assert!(close3(v[0].tangent, [1.0, 0.0, 0.0]));
    assert!(close3(v[0].binormal, [0.0, 1.0, 0.0]));
    // A stride that is not the declaration's is refused.
    assert!(
        decode_vertices(
            &VertexBuffer {
                stride: 24,
                ..b.clone()
            },
            None
        )
        .is_err()
    );
    // So is a declaration this reader does not know.
    assert!(
        decode_vertices(
            &VertexBuffer {
                declaration: 9,
                ..b
            },
            None
        )
        .is_err()
    );
}

#[test]
fn rigid_vertices_expand_over_the_compression_bounds() {
    let k = Compression {
        position: [[-2.0, 2.0], [0.0, 10.0], [1.0, 3.0]],
        texcoord: [[0.0, 4.0], [-1.0, 1.0]],
    };
    let mut data = Vec::new();
    for s in [32767i16, -32767, 0, 0, 0, 32767] {
        data.extend(s.to_be_bytes());
    }
    for n in [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
        data.extend(pack_dhen3n(n).to_be_bytes());
    }
    let b = VertexBuffer {
        count: 1,
        declaration: DECL_RIGID,
        stride: 24,
        data,
    };
    let v = decode_vertices(&b, Some(&k)).unwrap();
    assert!(close3(v[0].position, [2.0, 0.0, 2.0]));
    assert!(close(v[0].texcoord[0], 2.0) && close(v[0].texcoord[1], 1.0));
    // Without bounds a compressed buffer is an error, not raw shorts.
    assert!(decode_vertices(&b, None).is_err());
}

#[test]
fn lightmap_coordinates_are_unsigned_normalised() {
    let b = VertexBuffer {
        count: 2,
        declaration: DECL_LIGHTMAP,
        stride: 4,
        data: vec![0, 0, 0xff, 0xff, 0x80, 0x00, 0x40, 0x00],
    };
    let uv = decode_lightmap(&b).unwrap();
    assert_eq!(uv[0], [0.0, 1.0]);
    assert!(close(uv[1][0], 0.5) && close(uv[1][1], 0.25));
}

#[test]
fn lists_keep_every_triangle_and_strips_turn_every_other() {
    assert_eq!(
        triangles(&[0, 1, 2, 2, 1, 3], TRIANGLE_LIST, 0, 6).unwrap(),
        vec![[0, 1, 2], [2, 1, 3]]
    );
    assert!(triangles(&[0, 1, 2, 3], TRIANGLE_LIST, 0, 4).is_err());
    assert!(triangles(&[0, 1, 2], TRIANGLE_LIST, 1, 3).is_err());
    // 0 1 2 3, then a degenerate pair, then a restart.
    let strip = [0, 1, 2, 3, 3, 4, 0xffff, 5, 6, 7];
    assert_eq!(
        triangles(&strip, TRIANGLE_STRIP, 0, strip.len()).unwrap(),
        vec![[0, 1, 2], [2, 1, 3], [5, 6, 7]]
    );
    assert!(triangles(&strip, 4, 0, 3).is_err());
}

/// A resource with two buffers: four world vertices with lightmap
/// coordinates, and a list of two triangles.
fn invented_geometry() -> ResourceData {
    let mut def = vec![0u8; 0x100];
    let mut fixups = HashMap::new();
    let put = |d: &mut Vec<u8>, at: usize, v: u32| d[at..at + 4].copy_from_slice(&v.to_be_bytes());
    // Root at 0xc0: Xenon vertex buffers (2) at +0x18, index buffers (1) at +0x24.
    let root = 0xc0;
    put(&mut def, root + 0x18, 2);
    fixups.insert(root as u32 + 0x1c, Target::Definition(0x00));
    put(&mut def, root + 0x24, 1);
    fixups.insert(root as u32 + 0x28, Target::Definition(0x18));
    // Wrappers at 0x00 (vertex) and 0x18 (index).
    fixups.insert(0x00, Target::Definition(0x20));
    fixups.insert(0x0c, Target::Definition(0x40));
    fixups.insert(0x18, Target::Definition(0x60));
    // Vertex buffer structs.
    let mut page = Vec::new();
    for (at, count, decl, stride) in [
        (0x20usize, 4u32, DECL_WORLD, 32u16),
        (0x40, 4, DECL_LIGHTMAP, 4),
    ] {
        put(&mut def, at, count);
        def[at + 4..at + 6].copy_from_slice(&decl.to_be_bytes());
        def[at + 6..at + 8].copy_from_slice(&stride.to_be_bytes());
        put(&mut def, at + 8, count * u32::from(stride));
        fixups.insert(at as u32 + 0x14, Target::Primary(page.len() as u32));
        if decl == DECL_WORLD {
            for p in [
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
            ] {
                page.extend(world_vertex(p, [p[0], p[1]]));
            }
        } else {
            for i in 0..4u16 {
                page.extend((i * 0x4000).to_be_bytes());
                page.extend(0xffffu16.to_be_bytes());
            }
        }
    }
    // Index buffer struct.
    put(&mut def, 0x60, u32::from(TRIANGLE_LIST));
    put(&mut def, 0x64, 12);
    fixups.insert(0x70, Target::Primary(page.len() as u32));
    for i in [0u16, 1, 2, 0, 2, 3] {
        page.extend(i.to_be_bytes());
    }
    let mut padded = vec![0xee; 16];
    padded.extend(page);
    ResourceData {
        definition: def,
        root: root as u32,
        fixups,
        primary: Some((Arc::new(padded), 16)),
        secondary: None,
    }
}

#[test]
fn a_resource_s_buffers_and_mesh_decode() {
    let r = invented_geometry();
    let b = read_buffers(&r).unwrap();
    assert_eq!(b.vertex.len(), 2);
    assert_eq!(b.index.len(), 1);
    assert_eq!(b.index[0].indices, vec![0, 1, 2, 0, 2, 3]);
    let mesh = MeshDef {
        vertex_buffers: [0, 1, -1, -1, -1, -1, -1, -1],
        index_buffer: 0,
        primitive: TRIANGLE_LIST,
        parts: vec![
            PartDef {
                material: 3,
                kind: 2,
                index_start: 0,
                index_count: 3,
            },
            PartDef {
                material: 1,
                kind: 2,
                index_start: 3,
                index_count: 3,
            },
        ],
    };
    let m = decode_mesh(&b, &mesh, None, None).unwrap();
    assert_eq!(m.vertices.len(), 4);
    assert_eq!(m.triangle_count(), 2);
    assert_eq!(m.parts[0].material, 3);
    assert_eq!(m.parts[1].triangles, vec![[0, 2, 3]]);
    assert_eq!(m.vertices[2].position, [1.0, 1.0, 0.0]);
    assert!(close(m.vertices[2].lightmap.unwrap()[0], 0.5));
    // An instance's own coordinates on a mesh that has its own is refused.
    assert!(decode_mesh(&b, &mesh, None, Some(1)).is_err());
    // A primitive type the buffer disagrees with is refused.
    assert!(
        decode_mesh(
            &b,
            &MeshDef {
                primitive: TRIANGLE_STRIP,
                ..mesh.clone()
            },
            None,
            None
        )
        .is_err()
    );
    // A part past the buffer is refused.
    let mut far = mesh;
    far.parts[1].index_start = 6;
    assert!(decode_mesh(&b, &far, None, None).is_err());
}

#[test]
fn a_block_with_elements_and_no_fixup_is_an_error() {
    let mut r = invented_geometry();
    r.fixups.remove(&(r.root + 0x1c));
    assert!(read_buffers(&r).is_err());
}

/// A one-plane BSP in Halo 3's layout: solid below z = 0, the square
/// `[0,1]²` its one surface.
fn floor_blocks(material: i16) -> [Vec<u8>; 8] {
    let mut b: [Vec<u8>; 8] = Default::default();
    // Node: plane 0, back none (solid), front leaf 0.
    let node: u64 = 0 | (0xff_ffffu64 << 16) | ((0x80_0000u64) << 40);
    b[0].extend(node.to_be_bytes());
    for f in [0.0f32, 0.0, 1.0, 0.0] {
        b[1].extend(f.to_be_bytes());
    }
    // Leaf: flags 0, one reference from 0.
    b[2].extend([0, 0, 0, 1, 0, 0, 0, 0]);
    // Reference: plane 0, surface 0.
    b[3].extend([0, 0, 0x80, 0]);
    // Surface: plane 0, first edge 0, material, no breakable, flags two-sided | bit 6.
    b[5].extend(0u16.to_be_bytes());
    b[5].extend(0u16.to_be_bytes());
    b[5].extend(material.to_be_bytes());
    b[5].extend((-1i16).to_be_bytes());
    b[5].extend((-1i16).to_be_bytes());
    b[5].extend([0x41, 0]);
    // Four edges around the square, surface 0 on the left, none on the right.
    for k in 0..4u16 {
        for v in [k, (k + 1) % 4, (k + 1) % 4, (k + 3) % 4, 0, 0xffff] {
            b[6].extend(v.to_be_bytes());
        }
    }
    for (k, p) in [
        [0.0f32, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ]
    .iter()
    .enumerate()
    {
        for f in p {
            b[7].extend(f.to_be_bytes());
        }
        b[7].extend((k as u32).to_be_bytes());
    }
    for (i, s) in STRIDES.iter().enumerate() {
        assert_eq!(b[i].len() % s, 0, "block {i}");
    }
    b
}

#[test]
fn a_halo_3_bsp_reads_in_halo_2_s_layout() {
    let bsp = collision::decode(&floor_blocks(2), |m| Ok(m as u16 + 10)).unwrap();
    assert_eq!(bsp.nodes.len(), 1);
    assert_eq!(bsp.nodes[0].plane, 0);
    assert_eq!(bsp.nodes[0].back, Child::None);
    assert_eq!(bsp.nodes[0].front, Child::Leaf(0));
    assert_eq!((bsp.leaves[0].ref_count, bsp.leaves[0].first_ref), (1, 0));
    assert_eq!(bsp.refs[0].target(), Child2d::Surface(0));
    let s = bsp.surfaces[0];
    assert_eq!(s.material, 12);
    assert_eq!(s.breakable_surface, 0xff);
    assert_eq!(s.flags, 0x01, "bit 6 has no Halo 2 field");
    assert_eq!(bsp.surface_ring(0).len(), 4);
    assert!(collision::worst_plane_fit(&bsp).unwrap() < 1e-6);
    // Down through the floor hits at its middle; above it stays open.
    let hit = h1convert::query::first_hit(&bsp, [0.5, 0.5, 1.0], [0.5, 0.5, -1.0]).unwrap();
    assert!((hit - 0.5).abs() < 1e-6);
    assert!(h1convert::query::first_hit(&bsp, [0.5, 0.5, 2.0], [0.5, 0.5, 1.0]).is_none());
    // A surface with no material goes through the mapping as -1.
    let bsp =
        collision::decode(&floor_blocks(-1), |m| Ok(if m < 0 { 99 } else { m as u16 })).unwrap();
    assert_eq!(bsp.surfaces[0].material, 99);
}

#[test]
fn a_leaf_halo_2_cannot_hold_is_an_error() {
    let mut b = floor_blocks(0);
    b[2] = vec![0, 0, 1, 0, 0, 0, 0, 0]; // 256 references
    assert!(collision::decode(&b, |m| Ok(m as u16)).is_err());
    b[2] = vec![0, 0, 0, 1, 0, 1, 0, 0]; // first reference 0x10000
    assert!(collision::decode(&b, |m| Ok(m as u16)).is_err());
    // The flags are the first byte; the second is always zero.
    b[2] = vec![1, 0, 0, 1, 0, 0, 0, 0];
    assert_eq!(
        collision::decode(&b, |m| Ok(m as u16)).unwrap().leaves[0].flags,
        1
    );
    b[2] = vec![0, 1, 0, 1, 0, 0, 0, 0];
    assert!(collision::decode(&b, |m| Ok(m as u16)).is_err());
    // An empty leaf's first reference -1 is Halo 2's 0xffff; with references
    // it is still out of range.
    b[2] = vec![0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff];
    let leaf = &collision::decode(&b, |m| Ok(m as u16)).unwrap().leaves[0];
    assert_eq!((leaf.ref_count, leaf.first_ref), (0, 0xffff));
    b[2] = vec![0, 0, 0, 1, 0xff, 0xff, 0xff, 0xff];
    assert!(collision::decode(&b, |m| Ok(m as u16)).is_err());
}

#[test]
fn a_placement_moves_points_and_turns_directions() {
    let p = Placement {
        scale: 2.0,
        basis: [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        position: [10.0, 0.0, 5.0],
        definition: 0,
        flags: structure::COLLIDABLE,
        sphere: ([0.0; 3], 1.0),
        lightmap_texcoords: -1,
    };
    assert!(close3(p.point([1.0, 0.0, 0.0]), [10.0, 2.0, 5.0]));
    assert!(close3(p.point([0.0, 1.0, 1.0]), [8.0, 0.0, 7.0]));
    assert!(close3(
        p.inverse(p.point([0.3, -0.2, 0.9])),
        [0.3, -0.2, 0.9]
    ));
    assert!(close3(p.direction([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]));
    assert!(p.collidable());
}

#[test]
fn an_instance_goes_to_the_cluster_holding_it_or_the_nearest() {
    let boxes = [
        [0.0, 1.0, 0.0, 1.0, 0.0, 1.0],
        [5.0, 6.0, 0.0, 1.0, 0.0, 1.0],
    ];
    assert_eq!(structure::cluster_of(&boxes, [5.5, 0.5, 0.5]), 1);
    assert_eq!(structure::cluster_of(&boxes, [1.2, 0.5, 0.5]), 0);
    assert_eq!(structure::cluster_of(&boxes, [4.0, 0.5, 0.5]), 1);
}

#[test]
fn render_method_groups_pick_the_part_kind() {
    use h1convert::structure::{PART_KIND, PART_KIND_DECAL, PART_KIND_TRANSPARENT};
    let g = |s| h3map::FourCc::new(s).unwrap();
    assert_eq!(structure::part_kind(g("rmsh")), PART_KIND);
    assert_eq!(structure::part_kind(g("rmtr")), PART_KIND);
    assert_eq!(structure::part_kind(g("rmd ")), PART_KIND_DECAL);
    assert_eq!(structure::part_kind(g("rmhg")), PART_KIND_TRANSPARENT);
}

/// A converted structure of one cluster, the floor, and one placement of
/// the floor as an instance: the store tags name their placeholder
/// materials by key and carry the instance block.
#[test]
fn an_invented_structure_goes_to_store_tags() {
    use h1convert::structure::{Mesh, Vertex, pack};
    use structure::*;
    let floor = collision::decode(&floor_blocks(0), |m| Ok(m.max(0) as u16)).unwrap();
    let v = |x: f32, y: f32| Vertex {
        position: [x, y, 0.0],
        frame: [
            pack_normal([0.0, 0.0, 1.0]),
            pack_normal([0.0, 1.0, 0.0]),
            pack_normal([1.0, 0.0, 0.0]),
        ],
        texcoord: [x, y],
        lightmap: [x, y],
        incident: pack_normal([0.0, 0.0, 1.0]),
    };
    let mesh = Mesh {
        shader: "halo3\\invented\\floor".into(),
        page: None,
        cluster: 0,
        vertices: vec![v(0.0, 0.0), v(1.0, 0.0), v(1.0, 1.0), v(0.0, 1.0)],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
    };
    let sections = pack(&[mesh], &[0]);
    let shader = structure::key("halo3\\", SHADER, "invented\\Floor");
    let place = Placement {
        scale: 1.0,
        basis: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        position: [0.0, 0.0, 2.0],
        definition: 0,
        flags: COLLIDABLE,
        sphere: ([0.5, 0.5, 2.0], 1.0),
        lightmap_texcoords: -1,
    };
    let c = Converted {
        sbsp: structure::key("halo3\\", map::FourCC(*b"sbsp"), "invented\\level"),
        ltmp: structure::key("halo3\\", map::FourCC(*b"ltmp"), "invented\\level"),
        pieces: Vec::new(),
        sections,
        source_clusters: 1,
        leaf_clusters: vec![0],
        mopp: mopp::build_structure(&floor),
        collision: floor.clone(),
        definitions: vec![Definition {
            checksum: 7,
            centre: [0.5, 0.5, 0.0],
            radius: 1.0,
            collision: floor,
            mesh: -1,
            compression: -1,
        }],
        placements: vec![place],
        cluster_placements: vec![vec![0]],
        materials: vec![Material {
            key: shader.clone(),
            group: h3map::FourCc::new("rmsh").unwrap(),
            part_kind: 2,
        }],
        collision_materials: vec![CollisionMaterial {
            key: Some(shader.clone()),
            global_material: 4,
        }],
        bounds: [0.0, 1.0, 0.0, 1.0, -1.0, 3.0],
        checksum: 0x1234,
        source: Counts {
            vertices: 4,
            triangles: 2,
        },
        flipped: false,
    };
    assert_eq!(c.triangles(), 2);
    let [sbsp, ltmp] = c.to_store().unwrap();
    assert_eq!(sbsp.tag.key.path, "halo3\\invented\\level");
    assert_eq!(ltmp.tag.key.group, map::FourCC(*b"ltmp"));
    // The material key is a store key of the game, not a Halo 2 template, and it is lower case.
    assert!(sbsp.templates.is_empty());
    assert!(sbsp.tag.references().contains(&shader));
    assert_eq!(shader.path, "halo3\\invented\\floor");
    // The cluster's raw block is stored with the tag.
    assert!(!sbsp.raws.is_empty());
    let tags::repo::Body::Tree(tree) = &sbsp.tag.body else {
        panic!("a tree")
    };
    assert_eq!(tree.region, tags::repo::Region::Bsp);
}

// ---------------------------------------------------------------------------
// The owner's disc.

pub(crate) fn iso_path() -> Option<std::path::PathBuf> {
    if let Ok(p) = std::env::var("H3_ISO") {
        return Some(p.into());
    }
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    [
        here.join("../../../disc/halo3.iso"),
        here.join("../../../../../../disc/halo3.iso"),
    ]
    .into_iter()
    .find(|p| p.exists())
}

pub(crate) fn guardian() -> Option<structure::Converted> {
    guardian_with_tags().map(|(c, _)| c)
}

/// The conversion, and the triangles the source's tags say it draws: each
/// cluster's mesh and each placement's definition's mesh, a third of its
/// parts' index counts (Guardian's index buffers are lists), read from the
/// tags apart from the conversion.
fn guardian_with_tags() -> Option<(structure::Converted, usize)> {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return None;
    };
    let mut set = h3map::disc::open_set(
        || std::fs::File::open(&path).map(std::io::BufReader::new),
        "guardian",
    )
    .unwrap();
    let c = structure::convert(&mut set, 0, "halo3\\").unwrap();
    let m = &mut set.main;
    let fourcc = |s| h3map::FourCc::new(s).unwrap();
    let sbsp = m.read_typed(m.singleton(fourcc("sbsp")).unwrap()).unwrap();
    let light = m.read_typed(m.singleton(fourcc("sLdT")).unwrap()).unwrap();
    let meshes = light.root.block("lightmap_bsp_s").unwrap()[0]
        .block("meshes")
        .unwrap();
    let tris = |mesh: i64| -> usize {
        assert_eq!(
            meshes[mesh as usize].int("index_buffer_type"),
            Some(i64::from(TRIANGLE_LIST))
        );
        meshes[mesh as usize]
            .block("parts")
            .unwrap()
            .iter()
            .map(|p| p.int("index_count").unwrap() as usize / 3)
            .sum()
    };
    let mut want = 0;
    for cl in sbsp.root.block("clusters").unwrap() {
        let mi = cl.int("mesh_index").unwrap();
        if mi >= 0 {
            want += tris(mi);
        }
    }
    for p in sbsp.root.block("instanced_geometry_instances").unwrap() {
        let d = &c.definitions[p.int("instance_definition_index").unwrap() as usize];
        if d.mesh >= 0 {
            want += tris(i64::from(d.mesh));
        }
    }
    Some((c, want))
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_converts_with_the_source_s_triangles_and_vertices() {
    let Some((c, want)) = guardian_with_tags() else {
        return;
    };
    eprintln!(
        "{} pieces, {} vertices, {} triangles, {} clusters ({} spill), {} definitions, {} placements, flipped {}",
        c.pieces.len(),
        c.source.vertices,
        c.source.triangles,
        c.sections.len(),
        c.sections.len() - c.source_clusters,
        c.definitions.len(),
        c.placements.len(),
        c.flipped
    );
    assert!(c.source.triangles > 0 && c.source.vertices > 0);
    // The tags' own count, apart from the decoding.
    assert_eq!(c.source.triangles, want);
    // Every source triangle is drawn once.
    assert_eq!(c.triangles(), c.source.triangles);
    assert_eq!(
        c.pieces.iter().map(|p| p.triangles).sum::<usize>(),
        c.source.triangles
    );
    assert_eq!(
        c.pieces.iter().map(|p| p.vertices).sum::<usize>(),
        c.source.vertices
    );
    // Every placement with a mesh is a piece, and so is every cluster mesh.
    let instances = c
        .pieces
        .iter()
        .filter(|p| matches!(p.source, structure::Source::Instance(_)))
        .count();
    assert!(instances > 0 && instances <= c.placements.len());
    for s in &c.sections {
        assert!(s.vertices.len() <= 0xffff);
        assert!(s.indices.iter().all(|&i| usize::from(i) < s.vertices.len()));
    }
    // Lightmap coordinates are kept, in [0, 1].
    let lit = c
        .sections
        .iter()
        .flat_map(|s| &s.vertices)
        .filter(|v| v.lightmap != [0.0; 2])
        .count();
    assert!(lit > 0);
    assert!(
        c.sections
            .iter()
            .flat_map(|s| &s.vertices)
            .all(|v| v.lightmap.iter().all(|x| (0.0..=1.0).contains(x)))
    );
    // The store tags lay out.
    let [sbsp, ltmp] = c.to_store().unwrap();
    assert_eq!(
        sbsp.tag.key.path,
        "halo3\\levels\\multi\\guardian\\guardian"
    );
    assert_eq!(ltmp.tag.key.path, sbsp.tag.key.path);
    assert!(sbsp.templates.is_empty());
    // One raw block per cluster (identical empty ones are stored once).
    assert!(!sbsp.raws.is_empty() && sbsp.raws.len() <= c.sections.len());
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_every_collision_surface_fits_its_plane() {
    let Some(c) = guardian() else { return };
    let worst = collision::worst_plane_fit(&c.collision).expect("every index in range");
    assert!(worst < 0.01, "structure: {worst}");
    for (i, d) in c.definitions.iter().enumerate() {
        let w = collision::worst_plane_fit(&d.collision).expect("every index in range");
        assert!(w < 0.01, "definition {i}: {w}");
    }
    // The regenerated MOPP code keys every structure surface.
    let code = mopp::Code::parse(&c.mopp).unwrap();
    assert!(!code.bytecode.is_empty());
}

/// From just above, a short drop onto a sample of the upward-facing
/// one-sided structure surfaces hits the converted BSP, and so does a
/// crossing of a sample of the collidable instances' floors, taken through
/// the placement into the definition's BSP.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_answers_downward_queries_above_the_floor() {
    use h1convert::query::first_hit;
    let Some(c) = guardian() else { return };
    let centroid = |b: &tags::collision::Bsp, s: usize| {
        let ring = b.surface_ring(s);
        let n = ring.len() as f32;
        let mut m = [0.0f32; 3];
        for v in ring {
            for a in 0..3 {
                m[a] += b.vertices[v].point[a] / n;
            }
        }
        m
    };
    let floors = |b: &tags::collision::Bsp| -> Vec<usize> {
        (0..b.surfaces.len())
            .filter(|&s| {
                let p = b.planes[usize::from(b.surfaces[s].plane & 0x7fff)].0;
                let up = if b.surfaces[s].plane & 0x8000 != 0 {
                    -p[2]
                } else {
                    p[2]
                };
                up > 0.95 && b.surfaces[s].flags & 1 == 0
            })
            .collect()
    };
    let (mut tried, mut hit) = (0, 0);
    for s in floors(&c.collision).into_iter().step_by(7) {
        let m = centroid(&c.collision, s);
        tried += 1;
        if first_hit(
            &c.collision,
            [m[0], m[1], m[2] + 0.05],
            [m[0], m[1], m[2] - 0.05],
        )
        .is_some()
        {
            hit += 1;
        }
    }
    eprintln!("structure floors: {hit} of {tried}");
    assert!(tried >= 5 && hit * 10 >= tried * 9, "{hit} of {tried}");

    // Through a placement: a world segment crossing an instance's floor
    // along its moved normal, taken back into the definition's space.
    let (mut tried, mut hit) = (0, 0);
    for p in c.placements.iter().filter(|p| p.collidable()).step_by(11) {
        let d = &c.definitions[p.definition as usize];
        for s in floors(&d.collision).into_iter().take(1) {
            let m = p.point(centroid(&d.collision, s));
            let n = p.direction([0.0, 0.0, 1.0]);
            let off = p.scale * 0.05;
            let a = p.inverse(std::array::from_fn(|k| m[k] + n[k] * off));
            let b = p.inverse(std::array::from_fn(|k| m[k] - n[k] * off));
            tried += 1;
            if first_hit(&d.collision, a, b).is_some() {
                hit += 1;
            }
        }
    }
    eprintln!("instance floors: {hit} of {tried}");
    assert!(tried >= 5 && hit * 10 >= tried * 9, "{hit} of {tried}");
}
