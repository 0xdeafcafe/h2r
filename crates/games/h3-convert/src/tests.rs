//! Unit tests on invented buffers and BSPs; the disc tier reads Guardian
//! from `$H3_ISO` (default `disc/halo3.iso` in the main checkout) and skips
//! without it.

use std::collections::HashMap;
use std::sync::Arc;

use h3_map::resource::{ResourceData, Target};
use map::build::{Block, FixupKind};
use tags::collision::{BSP_BLOCKS_SIZE, Child, Child2d};

use crate::collision::{self, STRIDES};
use crate::geometry::*;
use crate::structure::{self, Placement, pack_normal};

mod campaign_starts;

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
        let back = h1_convert::structure::Vertex {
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
    // Unsigned normalised: 0 is each bound's minimum, 0xffff its maximum,
    // and 0x8000 (a signed reading's -1) just past the middle.
    let mut data = Vec::new();
    for u in [0xffffu16, 0x0000, 0x8000, 0, 0x0000, 0xffff] {
        data.extend(u.to_be_bytes());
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
    assert!(close3(v[0].position, [2.0, 0.0, 2.0]), "{:?}", v[0].position);
    assert!(close(v[0].texcoord[0], 0.0) && close(v[0].texcoord[1], 1.0), "{:?}", v[0].texcoord);
    // Without bounds a compressed buffer is an error, not raw shorts.
    assert!(decode_vertices(&b, None).is_err());
}

#[test]
fn rigid_values_either_side_of_0x8000_stay_neighbours() {
    // A signed reading puts 0x7fff at the maximum and 0x8000 at the
    // minimum: an edge between them spans the whole bounds.
    let k = Compression {
        position: [[0.0, 10.0]; 3],
        texcoord: [[0.0, 1.0]; 2],
    };
    let mut data = Vec::new();
    for u in [0x7fffu16, 0x8000] {
        for _ in 0..4 {
            data.extend(u.to_be_bytes());
        }
        data.extend([0u8; 4]);
        data.extend([0u8; 12]);
    }
    let b = VertexBuffer {
        count: 2,
        declaration: DECL_RIGID,
        stride: 24,
        data,
    };
    let v = decode_vertices(&b, Some(&k)).unwrap();
    for a in 0..3 {
        assert!((v[0].position[a] - 5.0).abs() < 1e-3, "{:?}", v[0].position);
        assert!((v[1].position[a] - v[0].position[a]).abs() < 1e-3, "{:?} {:?}", v[0].position, v[1].position);
    }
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
                water: false,
            },
            PartDef {
                material: 1,
                kind: 2,
                index_start: 3,
                index_count: 3,
                water: false,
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


/// Five world vertices in a fan of three triangles, and side streams.
fn side_streams(side: Vec<VertexBuffer>) -> (Buffers, MeshDef) {
    let mut data = Vec::new();
    for k in 0..5u32 {
        for f in [k as f32, 0.0, 0.0, 0.0, 0.0] {
            data.extend(f.to_be_bytes());
        }
        data.extend([0u8; 12]);
    }
    let mut vertex = vec![VertexBuffer { count: 5, declaration: DECL_WORLD, stride: 32, data }];
    let mut slots = [-1i16; 8];
    slots[0] = 0;
    for (k, b) in side.into_iter().enumerate() {
        vertex.push(b);
        slots[2 + k] = 1 + k as i16;
    }
    let buffers = Buffers {
        vertex,
        index: vec![IndexBuffer { primitive: u32::from(TRIANGLE_LIST), indices: vec![0, 1, 2, 0, 2, 3, 0, 3, 4] }],
    };
    let mesh = MeshDef {
        vertex_buffers: slots,
        index_buffer: 0,
        primitive: TRIANGLE_LIST,
        parts: vec![PartDef { material: 0, kind: 0, index_start: 0, index_count: 9, water: false }],
    };
    (buffers, mesh)
}

fn colours(values: &[f32]) -> VertexBuffer {
    let data = values.iter().flat_map(|f| f.to_be_bytes()).collect();
    VertexBuffer { count: (values.len() / 3) as u32, declaration: DECL_VERTEX_COLOR, stride: 12, data }
}

fn prt(declaration: u16, count: u32, stride: u16) -> VertexBuffer {
    VertexBuffer { count, declaration, stride, data: vec![0x40; (count * u32::from(stride)) as usize] }
}

#[test]
fn a_mesh_s_vertex_colour_is_carried_and_its_prt_named() {
    // Before, a mesh naming declaration 14 or 9 was unsupported: Guardian's
    // sky and halogram were not placed.
    let (b, mesh) = side_streams(vec![colours(&[0.5; 15]), prt(DECL_PRT_AMBIENT, 2, 4)]);
    let m = decode_mesh(&b, &mesh, None, None).unwrap();
    assert_eq!((m.vertices.len(), m.triangle_count()), (5, 3), "the vertices and triangles as before");
    // The colour is carried (one per vertex); the PRT is named as left out.
    assert_eq!(m.colours, vec![[0.5; 3]; 5]);
    assert_eq!(m.left_out.len(), 1, "{:?}", m.left_out);
    assert!(m.left_out[0].contains("ambient PRT occlusion (declaration 9)"), "{:?}", m.left_out);
    for (d, count, stride) in [(DECL_PRT_LINEAR, 5, 4), (DECL_PRT_QUADRATIC, 5, 12)] {
        let (b, mesh) = side_streams(vec![prt(d, count, stride)]);
        assert_eq!(decode_mesh(&b, &mesh, None, None).unwrap().left_out.len(), 1, "declaration {d}");
    }
}

#[test]
fn a_side_stream_of_the_wrong_shape_is_refused() {
    // Ambient PRT packs four vertices to an element: five take two.
    for side in [
        prt(DECL_PRT_AMBIENT, 5, 4),
        prt(DECL_PRT_LINEAR, 4, 4),
        prt(DECL_PRT_QUADRATIC, 5, 4),
        colours(&[0.5; 12]),
    ] {
        let d = side.declaration;
        let (b, mesh) = side_streams(vec![side]);
        assert!(decode_mesh(&b, &mesh, None, None).is_err(), "declaration {d}");
    }
    // An over-bright colour is not refused: the stream is not carried
    // (Cyberdyne's and Shrine's skies hold 1.106 and 1.016).
    let (b, mesh) = side_streams(vec![colours(&[0.5, 0.5, 1.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5])]);
    assert!(decode_mesh(&b, &mesh, None, None).is_ok());
    // Another declaration is still unsupported, named.
    let (b, mesh) = side_streams(vec![prt(3, 5, 4)]);
    let e = decode_mesh(&b, &mesh, None, None).unwrap_err().to_string();
    assert!(e.contains("vertex declaration 3"), "{e}");
    assert_eq!(side_stream(DECL_PRT_AMBIENT, 867), Some((4, 217, "ambient PRT occlusion")));
}

/// The fan of [`side_streams`] with its last two triangles a water part,
/// and water streams naming `corners` (vertex, water vertex) per triangle
/// over `water_vertices`.
fn water_mesh(corners: &[[(u16, u16); 3]], water_vertices: u32) -> (Buffers, MeshDef) {
    let triangles = VertexBuffer {
        count: corners.len() as u32,
        declaration: DECL_WATER_TRIANGLE,
        stride: 12,
        data: corners.iter().flatten().flat_map(|&(v, w)| [v.to_be_bytes(), w.to_be_bytes()]).flatten().collect(),
    };
    let vertices = VertexBuffer {
        count: water_vertices,
        declaration: DECL_WATER_VERTEX,
        stride: 36,
        data: (0..water_vertices * 9).flat_map(|k| (k as f32).to_be_bytes()).collect(),
    };
    let (b, mut mesh) = side_streams(vec![triangles, vertices]);
    mesh.parts = vec![
        PartDef { material: 0, kind: 2, index_start: 0, index_count: 3, water: false },
        PartDef { material: 1, kind: 3, index_start: 3, index_count: 6, water: true },
    ];
    (b, mesh)
}

#[test]
fn a_mesh_s_water_streams_are_checked_against_its_water_parts_and_read() {
    // Riverworld's river: declaration 26 in slot 6 failed the structure BSP.
    let good = [[(0, 0), (2, 1), (3, 2)], [(0, 0), (3, 2), (4, 3)]];
    let (b, mesh) = water_mesh(&good, 4);
    let m = decode_mesh(&b, &mesh, None, None).unwrap();
    assert_eq!((m.vertices.len(), m.triangle_count()), (5, 3), "every triangle draws, the water too");
    assert_eq!(m.parts[1].triangles, vec![[0, 2, 3], [0, 3, 4]]);
    assert!(m.left_out.is_empty(), "the water streams are carried: {:?}", m.left_out);
    // Water vertex k holds 9 k .. 9 k + 8; vertex 1 is on no water triangle.
    let w = |k: u16| Some(std::array::from_fn(|i| f32::from(9 * k) + i as f32));
    assert_eq!(m.water, vec![w(0), None, w(1), w(2), w(3)]);
    // The same corners in another order are the same triangle.
    let turned = [[(2, 1), (3, 2), (0, 0)], [(0, 0), (3, 2), (4, 3)]];
    assert!(decode_mesh(&water_mesh(&turned, 4).0, &mesh, None, None).is_ok());
    for (why, corners, n) in [
        ("a triangle the water part does not draw", [[(0, 0), (1, 1), (2, 2)], good[1]], 4),
        ("a water vertex past the stream", good, 3),
        ("a water vertex no triangle names", good, 5),
        ("a vertex with two water vertices", [good[0], [(0, 3), (3, 2), (4, 0)]], 4),
    ] {
        let (b, _) = water_mesh(&corners, n);
        assert!(decode_mesh(&b, &mesh, None, None).is_err(), "{why}");
    }
    // One triangle short of the water part.
    let (b, _) = water_mesh(&good[..1], 3);
    assert!(decode_mesh(&b, &mesh, None, None).is_err());
    // One water stream without the other.
    let (mut b, _) = water_mesh(&good, 4);
    b.vertex.pop();
    let mut alone = mesh.clone();
    alone.vertex_buffers[3] = -1;
    assert!(decode_mesh(&b, &alone, None, None).is_err());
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
        b[7].extend((k as u16).to_be_bytes());
        b[7].extend(0x7fffu16.to_be_bytes());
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
    assert_eq!(bsp.vertices[2].edge, 2);
    assert_eq!(bsp.surface_ring(0).len(), 4);
    assert!(collision::worst_plane_fit(&bsp).unwrap() < 1e-6);
    // Down through the floor hits at its middle; above it stays open.
    let hit = h1_convert::query::first_hit(&bsp, [0.5, 0.5, 1.0], [0.5, 0.5, -1.0]).unwrap();
    assert!((hit - 0.5).abs() < 1e-6);
    assert!(h1_convert::query::first_hit(&bsp, [0.5, 0.5, 2.0], [0.5, 0.5, 1.0]).is_none());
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
    // A first reference past 16 bits fits (its bits 16 to 22 go in the
    // flags byte); from 2^23 on it does not.
    b[2] = vec![1, 0, 0, 1, 0, 0x7f, 0x12, 0x34];
    let leaf = collision::decode(&b, |m| Ok(m as u16)).unwrap().leaves[0];
    assert_eq!((leaf.flags, leaf.ref_count, leaf.first_ref), (1, 1, 0x7f_1234));
    b[2] = vec![0, 0, 0, 1, 0, 0x80, 0, 0];
    assert!(collision::decode(&b, |m| Ok(m as u16)).is_err());
    // The flags are the first byte, bit 0 only; the second is always zero.
    b[2] = vec![1, 0, 0, 1, 0, 0, 0, 0];
    assert_eq!(
        collision::decode(&b, |m| Ok(m as u16)).unwrap().leaves[0].flags,
        1
    );
    b[2] = vec![2, 0, 0, 1, 0, 0, 0, 0];
    assert!(collision::decode(&b, |m| Ok(m as u16)).is_err());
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
    use h1_convert::structure::{PART_KIND, PART_KIND_DECAL, PART_KIND_TRANSPARENT};
    use h3_tags::shader::BlendMode;
    let g = |s| h3_map::FourCc::new(s).unwrap();
    let opaque = BlendMode::OPAQUE;
    assert_eq!(structure::part_kind(g("rmsh"), opaque), PART_KIND);
    assert_eq!(structure::part_kind(g("rmtr"), opaque), PART_KIND);
    assert_eq!(structure::part_kind(g("rmd "), opaque), PART_KIND_DECAL);
    assert_eq!(structure::part_kind(g("rmhg"), opaque), PART_KIND_TRANSPARENT);
    // Foliage is alpha tested in the opaque pass (blend_mode 0).
    assert_eq!(structure::part_kind(g("rmfl"), opaque), PART_KIND);
    // A blended material's parts sort with the transparents: glass
    // (alpha_blend, pre_multiplied_alpha) and any other blend.
    for mode in [BlendMode::ADDITIVE, BlendMode::ALPHA_BLEND, BlendMode::PRE_MULTIPLIED_ALPHA, BlendMode::DOUBLE_MULTIPLY] {
        assert_eq!(structure::part_kind(g("rmsh"), mode), PART_KIND_TRANSPARENT, "{mode:?}");
    }
    assert_eq!(structure::part_kind(g("rmd "), BlendMode::ALPHA_BLEND), PART_KIND_DECAL);
}

/// Halo 2's global materials as a base map lists them, for the tests: the
/// names the table maps to, in an arbitrary order.
pub(crate) fn halo2_globals() -> Vec<String> {
    let mut v = vec![crate::materials::DEFAULT.to_owned()];
    for (_, to) in crate::materials::TABLE {
        if !v.iter().any(|n| n == to) {
            v.push((*to).to_owned());
        }
    }
    v
}

/// Halo 2's global material names, from the Halo 2 disc's `beavercreek.map`
/// (`$H2_DISC`, else `disc/halo2.iso`), for the disc tier.
pub(crate) fn disc_halo2_globals() -> Vec<String> {
    use std::io::{BufReader, Cursor};
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let disc = std::env::var_os("H2_DISC").map(std::path::PathBuf::from).unwrap_or_else(|| {
        [here.join("../../../disc/halo2.iso"), here.join("../../../../../../disc/halo2.iso")]
            .into_iter()
            .find(|p| p.exists())
            .expect("the Halo 2 disc: set H2_DISC")
    });
    let mut iso = xiso::Xiso::open(BufReader::new(std::fs::File::open(&disc).unwrap())).unwrap();
    let e = iso
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| {
            e.path
                .rsplit(['/', '\\'])
                .next()
                .is_some_and(|f| f.eq_ignore_ascii_case("beavercreek.map"))
        })
        .expect("beavercreek.map on the Halo 2 disc");
    let bytes = iso.read(&e).unwrap();
    let mut map = map::Map::from_reader(Cursor::new(bytes)).unwrap();
    let meta = tags::object::Metadata::read(&mut map).unwrap();
    let names = h1_convert::materials::global_materials(&mut map, &meta).unwrap();
    assert!(names.len() > 100, "{} global materials", names.len());
    names
}

/// The default placement of the invented floor: two above the origin.
pub(crate) fn above_origin() -> Placement {
    Placement {
        scale: 1.0,
        basis: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        position: [0.0, 0.0, 2.0],
        definition: 0,
        flags: structure::COLLIDABLE,
        sphere: ([0.5, 0.5, 2.0], 1.0),
        lightmap_texcoords: -1,
    }
}

/// A converted structure of one cluster, the floor, and one placement of
/// the floor as an instance.
pub(crate) fn invented(place: Placement) -> structure::Converted {
    use h1_convert::structure::{Mesh, Vertex, pack};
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
    Converted {
        sbsp: structure::key("halo3\\", map::FourCC(*b"sbsp"), "invented\\level"),
        ltmp: structure::key("halo3\\", map::FourCC(*b"ltmp"), "invented\\level"),
        pieces: Vec::new(),
        sections,
        source_clusters: 1,
        leaf_clusters: vec![0],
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
            group: h3_map::FourCc::new("rmsh").unwrap(),
            part_kind: 2,
            path: "levels\\test\\shaders\\test".into(),
            native: Err("a placeholder".into()),
            chart: crate::shader::Chart::None,
        }],
        collision_materials: vec![CollisionMaterial {
            key: Some(shader.clone()),
            global_material: 4,
            global_name: "stone".into(),
        }],
        bounds: [0.0, 1.0, 0.0, 1.0, -1.0, 3.0],
        checksum: 0x1234,
        source: Counts {
            vertices: 4,
            triangles: 2,
        },
        flipped: false,
        losses: Losses::default(),
        left_out: Default::default(),
        scaled_definitions: 0,
        instance_clusters: Default::default(),
        visibility: Default::default(),
        overflow: Vec::new(),
        structure_slot: 0,
        rewound_portals: 0,
        acoustics: Default::default(),
        decals: Default::default(),
        plants: Default::default(),
        water: Vec::new(),
        fogged: true,
        cluster_slots: Vec::new(),
        camera_slots: 0,
        camera_lost: None,
        pathfinding: None,
    }
}

/// A structure's clusters name the authored fog's element, or none on a
/// level without one (docs/games/h3/scenario.md, "Fog and the structure").
#[test]
fn the_clusters_name_the_authored_fog_or_none() {
    let mut c = invented(above_origin());
    assert_eq!(c.cluster_atmosphere(), structure::ATMOSPHERE_ELEMENT);
    c.fogged = false;
    assert_eq!(c.cluster_atmosphere(), 0xff);
    assert!(c.to_store(&halo2_globals()).is_ok());
}

/// A level without authored fog whose palettes name settings has each
/// cluster name its camera atmosphere slot; a fogged level keeps the
/// authored element, and a level whose
/// palettes name nothing keeps none.
#[test]
fn the_clusters_name_their_camera_atmosphere_slot() {
    let mut c = invented(above_origin());
    let n = c.sections.len();
    c.cluster_slots = (0..n).map(|k| (k % 3) as u8).collect();
    c.camera_slots = 3;
    assert_eq!(c.cluster_atmospheres(), vec![structure::ATMOSPHERE_ELEMENT; n], "authored fog wins");
    c.fogged = false;
    assert_eq!(c.cluster_atmospheres(), c.cluster_slots);
    assert!(c.to_store(&halo2_globals()).is_ok());
    c.camera_slots = 0;
    assert_eq!(c.cluster_atmospheres(), vec![0xff; n], "one setting: the clusters name none");
}

/// An invented structure goes to store tags: the tags name their
/// placeholder materials by key and carry the instance block.
#[test]
fn an_invented_structure_goes_to_store_tags() {
    let shader = structure::key("halo3\\", structure::SHADER, "invented\\Floor");
    let c = invented(above_origin());
    assert_eq!(c.triangles(), 2);
    let built = c.to_store(&halo2_globals()).unwrap();
    let [sbsp, ltmp, ..] = &built[..] else { panic!("no sbsp and ltmp") };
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
// Collision materials and dropped flags.

#[test]
fn global_materials_map_by_an_explicit_table_and_unmapped_ones_are_named_errors() {
    use crate::materials::{DEFAULT, halo2_name, indices};
    let globals = halo2_globals();
    assert_eq!(halo2_name("Stone", &globals), Some("hard_terrain_stone"));
    assert_eq!(halo2_name("", &globals), Some(DEFAULT));
    // A name Halo 2 has too maps to itself; one it lacks does not.
    let mut with = globals.clone();
    with.push("soft_terrain_grass".into());
    assert_eq!(halo2_name("soft_terrain_grass", &with), Some("soft_terrain_grass"));
    assert_eq!(halo2_name("soft_terrain_grass", &globals), None);
    // Indices are positions in Halo 2's list, never 0 by default.
    let at = |n: &str| globals.iter().position(|g| g == n).unwrap() as i16;
    assert_eq!(
        indices(&["stone", "", "water"], &globals).unwrap(),
        [at("hard_terrain_stone"), at(DEFAULT), at("liquid_thin_water")]
    );
    // Every unmapped name is in one error, once.
    let e = indices(&["stone", "mystery", "other", "mystery"], &globals)
        .unwrap_err()
        .to_string();
    assert!(e.contains("\"mystery\"") && e.contains("\"other\""), "{e}");
    assert_eq!(e.matches("mystery").count(), 1, "{e}");
    // A table target the globals lack is named too.
    let e = indices(&["stone"], &["default_material".to_owned()])
        .unwrap_err()
        .to_string();
    assert!(e.contains("hard_terrain_stone"), "{e}");
    // The table maps onto distinct names the Halo 1 conversion also uses.
    for (_, to) in crate::materials::TABLE {
        assert!(
            *to == DEFAULT || h1_convert::materials::MATERIALS.iter().any(|(_, h2)| h2 == to),
            "{to}"
        );
    }
}

#[test]
fn surface_flag_bits_halo_2_has_no_field_for_are_counted() {
    let mut d = collision::Dropped::default();
    // The floor's flags are two-sided | slip.
    let bsp = collision::decode_counted(&floor_blocks(0), |m| Ok(m as u16), &mut d).unwrap();
    assert_eq!(bsp.surfaces[0].flags, 0x01);
    assert_eq!(d, collision::Dropped { slip: 1, plane_negated: 0, joined_panes: 0 });
    let mut b = floor_blocks(0);
    b[5][10] = 0xc1;
    collision::decode_counted(&b, |m| Ok(m as u16), &mut d).unwrap();
    assert_eq!(d, collision::Dropped { slip: 2, plane_negated: 1, joined_panes: 0 });
    b[5][10] = 0x3f;
    let mut none = collision::Dropped::default();
    let bsp = collision::decode_counted(&b, |m| Ok(m as u16), &mut none).unwrap();
    assert_eq!((bsp.surfaces[0].flags, none), (0x3f, collision::Dropped::default()));
}

#[test]
fn a_collision_material_is_written_with_its_halo_2_global_material() {
    let c = invented(above_origin());
    let globals = halo2_globals();
    let w = c.written(&globals).unwrap();
    let row = &child(&w.root, 0x0c).bytes;
    let want = globals.iter().position(|g| g == "hard_terrain_stone").unwrap() as u16;
    assert_ne!(want, 0);
    assert_eq!(u16::from_le_bytes([row[8], row[9]]), want);
    // A Halo 3 name Halo 2 has no material for is a named error, not 0.
    let mut bad = c.clone();
    bad.collision_materials[0].global_name = "bogus".into();
    let e = bad.to_store(&globals).unwrap_err().to_string();
    assert!(e.contains("\"bogus\""), "{e}");
    // The material added for surfaces with none takes the default.
    let mut none = c;
    none.collision_materials[0].global_name = String::new();
    let w = none.written(&globals).unwrap();
    let row = &child(&w.root, 0x0c).bytes;
    assert_eq!(u16::from_le_bytes([row[8], row[9]]), 0);
    assert_eq!(globals[0], crate::materials::DEFAULT);
}

// ---------------------------------------------------------------------------
// The written sbsp, read back the way the engine reads it.

/// The child block of `b` at field `offset`.
pub(crate) fn child(b: &Block, offset: usize) -> &Block {
    b.fixups
        .iter()
        .find_map(|f| match &f.kind {
            FixupKind::Block { child, .. } if f.offset as usize == offset => Some(child),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no block at {offset:#x}"))
}

/// The child block at `offset`, if any.
pub(crate) fn child_opt(b: &Block, offset: usize) -> Option<&Block> {
    b.fixups.iter().find_map(|f| match &f.kind {
        FixupKind::Block { child, .. } if f.offset as usize == offset => Some(child),
        _ => None,
    })
}

/// Load address of the rebuilt BSP payload (`decode_blocks` reads a payload
/// at offset 0 through a base four lower, so 0 would underflow).
const BASE: u32 = 0x1000;

/// The collision BSP whose eight block fields are at `at` in `el`.
pub(crate) fn bsp_from(el: &Block, at: usize) -> tags::collision::Bsp {
    let mut out = vec![0u8; BSP_BLOCKS_SIZE];
    let mut data: Vec<u8> = Vec::new();
    for i in 0..8 {
        let Some(c) = child_opt(el, at + 8 * i) else {
            continue;
        };
        let count = (c.bytes.len() / tags::collision::BSP_STRIDES[i]) as u32;
        out[8 * i..8 * i + 4].copy_from_slice(&count.to_le_bytes());
        let address = BASE + (BSP_BLOCKS_SIZE + data.len()) as u32;
        out[8 * i + 4..8 * i + 8].copy_from_slice(&address.to_le_bytes());
        data.extend(&c.bytes);
    }
    out.extend(data);
    tags::collision::Bsp::decode_blocks(&out, BASE, 0).unwrap()
}

pub(crate) fn f32_at(b: &[u8], o: usize) -> f32 {
    f32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

/// Placement `k` of the written block, as the engine reads it
/// (`sbsp+0x140`, `0x58` each).
fn placement_at(places: &Block, k: usize) -> Placement {
    let b = &places.bytes[structure::PLACEMENT * k..structure::PLACEMENT * (k + 1)];
    let v3 = |o: usize| [f32_at(b, o), f32_at(b, o + 4), f32_at(b, o + 8)];
    Placement {
        scale: f32_at(b, 0),
        basis: [v3(4), v3(0x10), v3(0x1c)],
        position: v3(0x28),
        definition: i16::from_le_bytes([b[0x34], b[0x35]]),
        flags: structure::COLLIDABLE,
        sphere: (v3(0x3c), f32_at(b, 0x48)),
        lightmap_texcoords: -1,
    }
}

/// What a query along the world segment `a` to `b` meets, resolved through
/// the written `sbsp` as the engine's instance trace does
/// (docs/engine/sim-collision/collision-queries-entries.md, entry E): the
/// leaves the segment passes give its clusters; each cluster's instance MOPP
/// (`+0xa8`, as written) gives the placement keys the segment's box reaches;
/// each placement (`sbsp+0x140`, as written) takes the segment into its
/// definition (`sbsp+0x138`, as written), whose BSP answers. The Havok side
/// is the definition's BSP physics slot: its MOPP, over the same local box.
/// The engine's query code is guest ABI over a guest image, so the kernels
/// are the same models its tests use (`mopp::query_aabb`,
/// `h1_convert::query`). `(first hit fraction, the Havok MOPP's keys in a box
/// round the hit point, the placement hit, the surfaces whose polygon box
/// holds the hit point)`. A BSP hit on a sheet's plane beyond its polygon
/// (the tree's solid is a half space there) holds no surface and keys none.
fn trace_written(
    c: &structure::Converted,
    w: &structure::Written,
    a: [f32; 3],
    b: [f32; 3],
) -> Option<(f64, Vec<u32>, usize, Vec<u32>)> {
    use h1_convert::query::{first_hit, leaf_at};
    let leaves = child(&w.root, 0x2c);
    let clusters = child(&w.root, 0x9c);
    let defs = child(&w.root, 0x138);
    let places = child(&w.root, 0x140);
    let mut seen: Vec<usize> = Vec::new();
    for k in 0..=64 {
        let t = k as f32 / 64.0;
        let p: [f32; 3] = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
        if let Some(leaf) = leaf_at(&c.collision, p) {
            let cl = usize::from(u16::from_le_bytes([leaves.bytes[8 * leaf], leaves.bytes[8 * leaf + 1]]));
            if !seen.contains(&cl) {
                seen.push(cl);
            }
        }
    }
    let mut best: Option<(f64, Vec<u32>, usize, Vec<u32>)> = None;
    for cl in seen {
        let Some(code) = child_opt(clusters, h1_convert::structure::CLUSTER * cl + structure::CLUSTER_INSTANCE_MOPP)
        else {
            continue;
        };
        let code = mopp::Code::parse(&code.bytes).unwrap();
        let aabb = mopp::Aabb {
            min: std::array::from_fn(|i| a[i].min(b[i])),
            max: std::array::from_fn(|i| a[i].max(b[i])),
        };
        for key in mopp::query_aabb(&code, &aabb).unwrap() {
            let pl = placement_at(places, key as usize);
            let at = structure::DEFINITION * pl.definition as usize;
            let bsp = bsp_from(defs, at + structure::DEFINITION_COLLISION);
            let (la, lb) = (pl.inverse(a), pl.inverse(b));
            let Some(f) = first_hit(&bsp, la, lb) else {
                continue;
            };
            // The Havok shape of the same definition: its MOPP over a small
            // box round the hit point in definition space (the BSP's hit is
            // on one of its surfaces, so the code must key one).
            let slot = child(defs, at + structure::DEFINITION_PHYSICS);
            let code = mopp::Code::parse(&child(slot, 0x64).bytes).unwrap();
            let hit: [f32; 3] = std::array::from_fn(|i| la[i] + (lb[i] - la[i]) * f as f32);
            let local = mopp::Aabb {
                min: hit.map(|v| v - 0.01),
                max: hit.map(|v| v + 0.01),
            };
            let keys = mopp::query_aabb(&code, &local).unwrap();
            // The surfaces the hit point is on, by their polygons' boxes.
            let want: Vec<u32> = (0..bsp.surfaces.len())
                .filter(|&i| {
                    let ring: Vec<[f32; 3]> =
                        bsp.surface_ring(i).into_iter().map(|v| bsp.vertices[v].point).collect();
                    !ring.is_empty()
                        && (0..3).all(|a| {
                            let lo = ring.iter().map(|p| p[a]).fold(f32::INFINITY, f32::min);
                            let hi = ring.iter().map(|p| p[a]).fold(f32::NEG_INFINITY, f32::max);
                            hit[a] >= lo - 0.01 && hit[a] <= hi + 0.01
                        })
                })
                .map(|i| i as u32)
                .collect();
            if best.as_ref().is_none_or(|(g, _, _, _)| f < *g) {
                best = Some((f, keys, key as usize, want));
            }
        }
    }
    best
}

/// A scaled placement takes a scaled copy of its definition: the copy's
/// BSP, with the placement at scale 1, answers where the scaled floor is.
#[test]
fn a_scaled_definition_collides_at_its_scale() {
    let c = invented(above_origin());
    let big = c.definitions[0].scaled(3.0);
    assert!(close(big.radius, 3.0) && close3(big.centre, [1.5, 1.5, 0.0]));
    let hit = h1_convert::query::first_hit(&big.collision, [2.5, 2.5, 1.0], [2.5, 2.5, -1.0]);
    assert!((hit.unwrap() - 0.5).abs() < 1e-6);
    assert!(collision::worst_plane_fit(&big.collision).unwrap() < 1e-6);
    // A floor at z = 0.5 doubled is at z = 1.
    let mut tall = c.definitions[0].clone();
    for p in &mut tall.collision.planes {
        p.0[3] = 0.5;
    }
    for v in &mut tall.collision.vertices {
        v.point[2] = 0.5;
    }
    let up = tall.scaled(2.0);
    let hit = h1_convert::query::first_hit(&up.collision, [0.5, 0.5, 2.0], [0.5, 0.5, 0.0]);
    assert!((hit.unwrap() - 0.5).abs() < 1e-6, "the plane at z = 1");
}

/// The keys the written level MOPP (`sbsp+0x1e0`) gives a box from `min`
/// to `max`, sorted.
fn level_keys(w: &structure::Written, min: [f32; 3], max: [f32; 3]) -> Vec<u32> {
    let code = mopp::Code::parse(&child(&w.root, 0x1e0).bytes).unwrap();
    let mut keys = mopp::query_aabb(&code, &mopp::Aabb { min, max }).unwrap();
    keys.sort_unstable();
    keys.dedup();
    keys
}

/// Havok reaches an instance only through the level's MOPP: a body's box
/// query on the structure shape (`0x001eea50`) takes each type 2 key to the
/// placement's definition surfaces. A box at the placed floor gets the
/// placement's key; one at the structure's own floor gets its surface and
/// not the placement; a placement that does not collide has no key.
#[test]
fn the_level_mopp_keys_each_collidable_placement() {
    let place = Placement {
        position: [10.0, 20.0, 2.0],
        sphere: ([10.5, 20.5, 2.0], 1.0),
        ..above_origin()
    };
    let instance = mopp::geom::instance_key(0);
    assert_eq!(instance >> 29, 2);
    let c = invented(place);
    let w = c.written(&halo2_globals()).unwrap();
    let on_instance = level_keys(&w, [10.4, 20.4, 1.9], [10.6, 20.6, 2.1]);
    assert_eq!(on_instance, [instance], "a body on the placed floor");
    let on_structure = level_keys(&w, [0.4, 0.4, -0.1], [0.6, 0.6, 0.1]);
    assert_eq!(on_structure, [mopp::geom::structure_key(0)], "a body on the structure floor");
    assert_eq!(c.level_mopp().unwrap(), child(&w.root, 0x1e0).bytes);

    let c = invented(Placement { flags: 0, ..place });
    let w = c.written(&halo2_globals()).unwrap();
    assert!(level_keys(&w, [10.4, 20.4, 1.9], [10.6, 20.6, 2.1]).is_empty());
}

/// The floor placed rotated a quarter turn and moved: a segment over the
/// moved floor hits it, one over the floor's own definition space does not,
/// and the Havok shape's MOPP keys the floor's surface.
#[test]
fn a_query_resolves_an_instance_through_the_written_sbsp() {
    let place = Placement {
        scale: 1.0,
        basis: [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        position: [10.0, 20.0, 2.0],
        definition: 0,
        flags: structure::COLLIDABLE,
        sphere: ([9.5, 20.5, 2.0], 1.0),
        lightmap_texcoords: -1,
    };
    let c = invented(place);
    let w = c.written(&halo2_globals()).unwrap();
    // The placement as written is the placement given.
    let read = placement_at(child(&w.root, 0x140), 0);
    assert_eq!((read.scale, read.basis, read.position), (1.0, place.basis, place.position));
    assert_eq!(read.sphere, place.sphere);
    // Down through the moved floor: at its middle, half way.
    let (f, keys, _, _) = trace_written(&c, &w, [9.5, 20.5, 3.0], [9.5, 20.5, 1.0]).expect("hit");
    assert!((f - 0.5).abs() < 1e-5, "{f}");
    assert_eq!(keys, [0], "the Havok MOPP keys surface 0");
    // The same drop over the definition's own space misses: only the
    // placement's transform puts the floor here.
    assert!(trace_written(&c, &w, [0.5, 0.5, 3.0], [0.5, 0.5, 1.0]).is_none());
    // Above the moved floor, a segment that stops short of it misses.
    assert!(trace_written(&c, &w, [9.5, 20.5, 3.0], [9.5, 20.5, 2.5]).is_none());
    // The definition's BSP physics slot: a Havok shape over its BSP, its
    // box the BSP's, its null owner selecting structure materials.
    let defs = child(&w.root, 0x138);
    let slot = child(defs, structure::DEFINITION_PHYSICS);
    assert_eq!(slot.bytes.len(), tags::collision::BSP_PHYSICS_SIZE);
    assert_eq!(u16::from_le_bytes([slot.bytes[6], slot.bytes[7]]), 0x81);
    assert_eq!((f32_at(&slot.bytes, 0x10), f32_at(&slot.bytes, 0x20)), (0.5, 0.5));
    assert!(slot.fixups.iter().any(|f| f.offset == 0x30 && f.kind == FixupKind::TagId(map::TagId::NULL)));
    let count = defs.fixups.iter().find_map(|f| match &f.kind {
        FixupKind::Block { count, .. } if f.offset as usize == structure::DEFINITION_PHYSICS => Some(*count),
        _ => None,
    });
    assert_eq!(count, Some(1));
    // Its code keys every surface of the BSP once.
    let code = mopp::Code::parse(&child(slot, 0x64).bytes).unwrap();
    let all = mopp::Aabb { min: [-1.0; 3], max: [2.0; 3] };
    let mut keys = mopp::query_aabb(&code, &all).unwrap();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys, [0]);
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
    converted_with_tags("guardian")
}

/// [`guardian_with_tags`] for any one-BSP multiplayer map.
fn converted_with_tags(stem: &str) -> Option<(structure::Converted, usize)> {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return None;
    };
    let mut set = h3_map::disc::open_set(
        || std::fs::File::open(&path).map(std::io::BufReader::new),
        stem,
    )
    .unwrap();
    let c = structure::convert(&mut set, 0, "halo3\\").unwrap();
    let m = &mut set.main;
    let fourcc = |s| h3_map::FourCc::new(s).unwrap();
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
        "{} pieces, {} vertices, {} triangles, {} clusters ({} sections past their first), {} definitions, {} placements, flipped {}",
        c.pieces.len(),
        c.source.vertices,
        c.source.triangles,
        c.sections.len(),
        c.overflow.len(),
        c.definitions.len(),
        c.placements.len(),
        c.flipped
    );
    assert!(c.source.triangles > 0 && c.source.vertices > 0);
    // The tags' own count, apart from the decoding.
    assert_eq!(c.source.triangles, want);
    // Every source triangle is drawn once in each cluster it lies in.
    let copies = c.instance_clusters.copies;
    assert_eq!(c.triangles(), c.source.triangles + copies + c.decals.triangles + c.plants.triangles);
    assert_eq!(
        c.pieces.iter().map(|p| p.triangles).sum::<usize>(),
        c.source.triangles + copies
    );
    // Every placement with a mesh has a piece in each cluster it lies in.
    let instances: std::collections::BTreeSet<usize> = c
        .pieces
        .iter()
        .filter_map(|p| match p.source {
            structure::Source::Instance(i) => Some(i),
            structure::Source::Cluster(_) => None,
        })
        .collect();
    assert!(!instances.is_empty() && instances.len() <= c.placements.len());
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
    let built = c.to_store(&disc_halo2_globals()).unwrap();
    let [sbsp, ltmp, ..] = &built[..] else { panic!("no sbsp and ltmp") };
    assert_eq!(
        sbsp.tag.key.path,
        "halo3\\levels\\multi\\guardian\\guardian"
    );
    assert_eq!(ltmp.tag.key.path, sbsp.tag.key.path);
    assert!(sbsp.templates.is_empty());
    // One raw block per cluster (identical empty ones are stored once).
    assert!(!sbsp.raws.is_empty() && sbsp.raws.len() <= c.sections.len());
}

/// Riverworld (Valhalla): its river's cluster meshes carry water parts
/// with their streams (declarations 26 and 27), and its instanced
/// equipment ambient PRT; the BSP converts with every triangle drawn: the
/// water parts leave the sections as the water pack's surfaces, each
/// vertex with its water values (docs/games/h3/geometry.md, "Water
/// streams"; docs/engine/native-render/water.md).
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO) and the Halo 2 disc ($H2_DISC)"]
fn disc_riverworld_s_bsp_0_converts_with_its_water_as_surfaces() {
    let Some((c, want)) = converted_with_tags("riverworld") else {
        return;
    };
    let water: usize = c.water.iter().map(|w| w.surface.triangles.len()).sum();
    eprintln!(
        "{} pieces, {} vertices, {} triangles, {} clusters ({} sections past their first), {} definitions, {} placements, {} water surfaces ({water} triangles), left out {:?}",
        c.pieces.len(),
        c.source.vertices,
        c.source.triangles,
        c.sections.len(),
        c.overflow.len(),
        c.definitions.len(),
        c.placements.len(),
        c.water.len(),
        c.left_out
    );
    // The water parts leave the source count with the sections; the
    // decals' triangles join the sections.
    assert_eq!(c.source.triangles + water, want, "source {} water {water}", c.source.triangles);
    assert_eq!(
        c.triangles(),
        c.source.triangles + c.instance_clusters.copies + c.decals.triangles + c.plants.triangles,
        "drawn: decals {}, plants {}, instance copies {}",
        c.decals.triangles,
        c.plants.triangles,
        c.instance_clusters.copies
    );
    // Eleven cluster meshes carry the river, every vertex with its water
    // values; no water stream is a loss.
    let clusters: std::collections::BTreeSet<u32> = c.water.iter().map(|w| w.surface.cluster).collect();
    assert_eq!(clusters.len(), 11);
    assert!(c.water.iter().all(|w| w.method.ends_with("riverworld_water_rough")));
    assert!(c.water.iter().all(|w| w.surface.vertices.iter().all(|v| v.water[0] > 3.0 && v.water[0] < 3.3)), "the amplitude, about 3.178");
    let count = |what: &str| c.left_out.iter().find(|(k, _)| k.contains(what)).map(|(_, &n)| n);
    assert_eq!(count("water"), None);
    assert!(count("ambient PRT occlusion (declaration 9)").is_some_and(|n| n > 0));
    // The river's material draws its water parts as transparent.
    let water = c
        .materials
        .iter()
        .find(|m| m.path.ends_with("riverworld_water_rough"))
        .expect("the river's material");
    assert_eq!(water.part_kind, h1_convert::structure::PART_KIND_TRANSPARENT);
    // The rock and grass decals land on the terrain (docs/games/h3/decals.md):
    // most of the listed decals draw, each family's material a decal part.
    eprintln!("decals {:?}", c.decals);
    assert!(c.decals.listed > 200, "{:?}", c.decals);
    assert!(c.decals.placed * 4 >= c.decals.listed * 3, "{:?}", c.decals);
    assert!(c.decals.triangles >= c.decals.placed);
    assert!(c.materials.iter().any(|m| m.path.ends_with("granite_decal") && m.part_kind == h1_convert::structure::PART_KIND_DECAL));
    let built = c.to_store(&disc_halo2_globals()).unwrap();
    let [sbsp, ltmp, ..] = &built[..] else { panic!("no sbsp and ltmp") };
    assert_eq!(sbsp.tag.key.path, "halo3\\levels\\multi\\riverworld\\riverworld");
    assert_eq!(ltmp.tag.key.path, sbsp.tag.key.path);
}

/// A Halo 3 cluster box whose maxima are `f32::MAX` (Riverworld's) bounds
/// nothing and leaves the world bounds to the vertices; a real cluster box
/// still grows them; an inverted or infinite box is left out too.
#[test]
fn a_cluster_box_at_f32_max_stays_out_of_the_world_bounds() {
    let points = [[0.0, -2.0, 1.0], [10.0, 4.0, 3.0]];
    let sentinel = [-1.0, f32::MAX, -3.0, f32::MAX, 0.5, f32::MAX];
    let inverted = [f32::MAX, -f32::MAX, f32::MAX, -f32::MAX, f32::MAX, -f32::MAX];
    let infinite = [0.0, f32::INFINITY, 0.0, 1.0, 0.0, 1.0];
    let real = [-5.0, 2.0, -2.0, 4.0, 1.0, 20.0];
    assert!(!structure::bounded_box(&sentinel));
    assert!(!structure::bounded_box(&inverted));
    assert!(!structure::bounded_box(&infinite));
    assert!(structure::bounded_box(&real));
    let b = structure::world_bounds(points.into_iter(), &[sentinel, inverted, infinite, real]).unwrap();
    assert_eq!(b, [-5.0, 10.0, -2.0, 4.0, 1.0, 20.0]);
    let none = structure::world_bounds(points.into_iter(), &[sentinel]).unwrap();
    assert_eq!(none, [0.0, 10.0, -2.0, 4.0, 1.0, 3.0]);
    // A vertex at the sentinel is an error, never written.
    assert!(structure::world_bounds([[0.0, 0.0, f32::MAX]].into_iter(), &[]).is_err());
}

/// Riverworld (Valhalla): the world bounds the `sbsp` holds at `+0x34` and
/// gives Havok's broadphase at `+0x1ec` are a finite box round the level.
/// With Halo 3's `f32::MAX` cluster maxima there, Havok's broadphase spans
/// 3.4e38, every body quantises into the border phantoms the world is
/// built with (`0x002784c0`), and the border's callback (`0x002789f0`)
/// deletes it (`0x000b8540`): the player's biped never lives
/// (docs/games/h3/geometry.md, "World bounds").
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO) and the Halo 2 disc ($H2_DISC)"]
fn disc_riverworld_s_world_bounds_are_a_finite_box() {
    let Some((c, _)) = converted_with_tags("riverworld") else {
        return;
    };
    eprintln!("world bounds {:?}", c.bounds);
    assert!(structure::bounded_box(&c.bounds), "{:?}", c.bounds);
    // Every collision vertex is inside, and no axis spans orders of
    // magnitude past the level.
    for v in &c.collision.vertices {
        for a in 0..3 {
            assert!(c.bounds[2 * a] <= v.point[a] && v.point[a] <= c.bounds[2 * a + 1]);
        }
    }
    assert!((0..3).all(|a| c.bounds[2 * a + 1] - c.bounds[2 * a] < 1.0e4), "{:?}", c.bounds);
    let w = c.written(&disc_halo2_globals()).unwrap();
    let at = |o: usize| f32_at(&w.root.bytes, o);
    let [x0, x1, y0, y1, z0, z1] = c.bounds;
    assert_eq!((0..6).map(|k| at(0x34 + 4 * k)).collect::<Vec<_>>(), c.bounds.to_vec());
    assert_eq!((0..6).map(|k| at(0x1ec + 4 * k)).collect::<Vec<_>>(), vec![x0, y0, z0, x1, y1, z1]);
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
    let code = mopp::Code::parse(&c.level_mopp().unwrap()).unwrap();
    assert!(!code.bytecode.is_empty());
}

/// From just above, a short drop onto a sample of the upward-facing
/// one-sided structure surfaces hits the converted BSP, and so does a
/// crossing of a sample of the collidable instances' floors, taken through
/// the placement into the definition's BSP.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_answers_downward_queries_above_the_floor() {
    use h1_convert::query::first_hit;
    let Some(c) = guardian() else { return };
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

    // Through a placement, in memory: the definition's BSP under the
    // in-memory placement. That bypasses what is serialized; the next test
    // resolves through the written sbsp.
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

fn centroid(b: &tags::collision::Bsp, s: usize) -> [f32; 3] {
    let ring = b.surface_ring(s);
    let n = ring.len() as f32;
    let mut m = [0.0f32; 3];
    for v in ring {
        for a in 0..3 {
            m[a] += b.vertices[v].point[a] / n;
        }
    }
    m
}

/// The upward-facing one-sided surfaces of `b`.
fn floors(b: &tags::collision::Bsp) -> Vec<usize> {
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
}

/// Guardian's collision materials: every Halo 3 global material name maps
/// through the table (or is Halo 2's own name) to a Halo 2 global material,
/// and the names are printed. A name the table lacks fails here, named.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_collision_materials_map_to_halo_2_global_materials() {
    let Some(c) = guardian() else { return };
    let mut names: Vec<&str> = c
        .collision_materials
        .iter()
        .map(|m| m.global_name.as_str())
        .collect();
    names.sort_unstable();
    names.dedup();
    eprintln!("guardian's global material names: {names:?}");
    let globals = disc_halo2_globals();
    // Every table target is a global material of the Halo 2 disc.
    for (_, to) in crate::materials::TABLE {
        assert!(globals.iter().any(|g| g == to), "{to} is not a Halo 2 global material");
    }
    let got = crate::materials::indices(&names, &globals);
    assert!(got.is_ok(), "{}", got.unwrap_err());
    for n in &names {
        eprintln!("  {n:?} -> {:?}", crate::materials::halo2_name(n, &globals));
    }
}

/// Guardian's instances carry what Halo 2's engine and Havok need, read back
/// from the written sbsp: a BSP physics slot per definition whose MOPP keys
/// each surface once, and a floor sample of the collidable placements that
/// resolves through placement, cluster MOPP and the definition's BSP. The
/// named losses are printed.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_resolves_instances_through_the_written_sbsp() {
    let Some(c) = guardian() else { return };
    eprintln!("losses: {:?}; scaled copies: {}", c.losses, c.scaled_definitions);
    assert!(
        c.placements.iter().all(|p| !p.collidable() || (p.scale - 1.0).abs() <= 1e-4),
        "a collidable placement keeps a scale"
    );
    let w = c.written(&disc_halo2_globals()).unwrap();
    let defs = child(&w.root, 0x138);
    let mut slots = 0;
    for (i, d) in c.definitions.iter().enumerate() {
        let slot = child(defs, structure::DEFINITION * i + structure::DEFINITION_PHYSICS);
        assert_eq!(slot.bytes.len(), tags::collision::BSP_PHYSICS_SIZE);
        slots += 1;
        if d.collision.surfaces.is_empty() {
            continue;
        }
        let code = mopp::Code::parse(&child(slot, 0x64).bytes).unwrap();
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for v in &d.collision.vertices {
            for a in 0..3 {
                lo[a] = lo[a].min(v.point[a] - 1.0);
                hi[a] = hi[a].max(v.point[a] + 1.0);
            }
        }
        let mut keys = mopp::query_aabb(&code, &mopp::Aabb { min: lo, max: hi }).unwrap();
        keys.sort_unstable();
        keys.dedup();
        let want: Vec<u32> = (0..d.collision.surfaces.len() as u32).collect();
        assert_eq!(keys, want, "definition {i}");
    }
    assert_eq!(slots, c.definitions.len());
    let (mut tried, mut hit, mut physics, mut buried, mut off_polygon, mut unkeyed) =
        (0, 0, 0, 0, 0, 0);
    let mut unlisted = 0;
    for (i, p) in c.placements.iter().enumerate().filter(|(_, p)| p.collidable()).step_by(11) {
        let d = &c.definitions[p.definition as usize];
        for s in floors(&d.collision).into_iter().take(1) {
            let m = p.point(centroid(&d.collision, s));
            let n = p.direction([0.0, 0.0, 1.0]);
            // The engine's query starts in a leaf of the structure BSP, as the
            // player's does: start in the first empty space above the floor
            // (an instance buried in solid structure has none and is
            // counted apart).
            let b: [f32; 3] = std::array::from_fn(|k| m[k] - n[k] * 0.05);
            let Some(a) = [0.05f32, 0.25, 0.5, 1.0, 2.0]
                .map(|h| std::array::from_fn::<f32, 3, _>(|k| m[k] + n[k] * h))
                .into_iter()
                .find(|a| h1_convert::query::leaf_at(&c.collision, *a).is_some())
            else {
                buried += 1;
                continue;
            };
            tried += 1;
            if let Some((f, keys, placed, want)) = trace_written(&c, &w, a, b) {
                hit += 1;
                // Havok's way in: the level MOPP keys the placement at the hit.
                let at: [f32; 3] = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * f as f32);
                let level = level_keys(&w, at.map(|v| v - 0.01), at.map(|v| v + 0.01));
                if !level.contains(&mopp::geom::instance_key(placed)) {
                    eprintln!("level MOPP lacks placement {placed} at {at:?}");
                    unlisted += 1;
                }
                if want.is_empty() {
                    // The hit is on a sheet's plane beyond its polygons.
                    off_polygon += 1;
                } else {
                    physics += 1;
                    let missing: Vec<u32> =
                        want.iter().copied().filter(|k| !keys.contains(k)).collect();
                    if !missing.is_empty() {
                        eprintln!(
                            "Havok MOPP lacks {missing:?}: placement {i}, hit placement {placed} (definition {}), keys {keys:?}",
                            c.placements[placed].definition
                        );
                        unkeyed += 1;
                    }
                }
            } else {
                // Why: no leaf at the segment (solid in the structure BSP),
                // the placement in no cluster's list, or the BSP missed.
                eprintln!(
                    "miss: placement {i} definition {} leaf {} listed {} in-memory hit {}",
                    p.definition,
                    h1_convert::query::leaf_at(&c.collision, a).is_some(),
                    c.cluster_placements.iter().any(|l| l.contains(&(i as u16))),
                    h1_convert::query::first_hit(&d.collision, p.inverse(a), p.inverse(b)).is_some(),
                );
            }
        }
    }
    eprintln!("instance floors through the written sbsp: {hit} of {tried} ({buried} buried in solid structure); {off_polygon} hits beyond any polygon; Havok MOPP keyed the hit surface on {physics} with {unkeyed} missing");
    assert!(tried >= 5 && hit * 10 >= tried * 9, "{hit} of {tried}");
    assert_eq!(unkeyed, 0, "the Havok MOPP lacks a surface at a hit");
    assert_eq!(unlisted, 0, "the level MOPP lacks a placement at a hit");
    assert_eq!(physics + off_polygon, hit);
}

/// The waypoint and ring panels use the standard diffuse glow in an additive halogram.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_waypoint_and_ring_glow_use_the_authored_maps() {
    use h3_tags::shader::{BlendMode, Family, map_key};
    use crate::shader::{self, Chart};
    let Some(path) = iso_path() else { return };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap();
    for (name, texture) in [
        (r"objects\halograms\070lc_waypoint_reveal\halogram_control_secondary\shaders\secondary_panel",
         r"objects\halograms\bitmaps\forerunner_holo_shapes"),
        (r"objects\halograms\070lc_waypoint_reveal\waypoint\shaders\waypoint_icon",
         r"objects\halograms\070lc_waypoint_reveal\waypoint\bitmaps\waypoint_seams"),
        (r"objects\halograms\120_halo\shaders\haloring_alpha_outer",
         r"objects\halograms\bitmaps\static_vertical"),
    ] {
        let id = shader::find(&set.main, name).unwrap_or_else(|| panic!("missing {name}"));
        let (family, blend) = shader::native_of(&mut set.main, id).unwrap();
        assert_eq!((family, blend), (Family::Halogram, BlendMode::ADDITIVE), "{name}");
        let rm = shader::read(&mut set.main, id).unwrap();
        let panel = shader::stored(family, &rm.picks, &rm.params, Chart::None).shader;
        let glow = panel.self_illum.as_ref().expect("glow");
        assert_eq!(glow.times_diffuse, Some(0.0), "{name}");
        assert_eq!(glow.maps[0], Some(map_key(texture)), "{name}");
        if name.ends_with("secondary_panel") {
            assert_eq!(panel.layers[0].transforms[0], [2.0, 2.0, 0.0, 0.0]);
            assert_eq!(panel.layers[0].transforms[1], [16.0, 16.0, 0.0, 0.0]);
        }
    }
}

/// Guardian's glass and its light volume blend: the glass platforms are
/// standard pre-multiplied alpha, the centre platform's glass alpha
/// blended, the light volume a halogram drawn additive, each a
/// transparent part (docs/games/h3/materials.md, "Blend modes").
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_glass_and_the_halogram_are_blended() {
    use h1_convert::structure::PART_KIND_TRANSPARENT;
    use h3_tags::shader::{BlendMode, Family};
    let Some(c) = guardian() else { return };
    let Some(path) = iso_path() else { return };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap();
    let want = [
        ("levels\\multi\\guardian\\shaders\\guardian_glass_platform", Family::Standard, BlendMode::PRE_MULTIPLIED_ALPHA),
        ("levels\\multi\\guardian\\shaders\\guardian_glass_liftroom", Family::Standard, BlendMode::PRE_MULTIPLIED_ALPHA),
        ("levels\\multi\\guardian\\shaders\\guardian_centerplatform_glass", Family::Standard, BlendMode::ALPHA_BLEND),
        ("levels\\multi\\guardian\\shaders\\guardian_light_volume_a", Family::Halogram, BlendMode::ADDITIVE),
    ];
    for (name, family, blend) in want {
        let id = crate::shader::find(&set.main, name).unwrap_or_else(|| panic!("{name}: not on the disc"));
        assert_eq!(crate::shader::native_of(&mut set.main, id), Ok((family, blend)), "{name}");
        let m = c
            .materials
            .iter()
            .find(|m| m.path.eq_ignore_ascii_case(name))
            .unwrap_or_else(|| panic!("{name}: not a structure material"));
        assert_eq!((m.native.clone(), m.part_kind), (Ok(family), PART_KIND_TRANSPARENT), "{name}");
    }
    // Every other native material stays opaque (a render method may be
    // more than one structure material).
    let blended: std::collections::BTreeSet<String> = c
        .materials
        .iter()
        .filter(|m| m.native.is_ok() && m.part_kind == PART_KIND_TRANSPARENT)
        .map(|m| m.path.to_ascii_lowercase())
        .collect();
    assert_eq!(blended.len(), 4, "Guardian's four blended render methods: {blended:?}");
}

/// Riverworld (Valhalla): its six terrain materials, four of them with a
/// fourth material (`material_3`), all draw in the terrain family, and
/// each map they name packs. With `material_3` refused they were Halo 2's
/// placeholder `shaders\invalid`, whose `grid_256x256` drew the ground
/// as a rainbow grid. riverworld_ground's fourth layer reads its maps and
/// its `diffuse_coefficient_m_3` (docs/games/h3/materials.md, "The
/// terrain family").
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_riverworld_s_terrain_draws_in_the_terrain_family() {
    use h3_tags::shader::Family;

    use crate::shader::{self, Chart};
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "riverworld").unwrap();
    let rmtr = h3_map::FourCc::new("rmtr").unwrap();
    let terrain: Vec<_> = set
        .main
        .tags_of_group(rmtr)
        .into_iter()
        .filter(|&id| set.main.tag_name(id).is_some_and(|n| n.starts_with("levels\\multi\\riverworld\\")))
        .collect();
    assert_eq!(terrain.len(), 6, "Riverworld's terrain materials");
    let mut pages = h3_map::bitmap::Pages::default();
    let mut four = 0;
    for id in terrain {
        let name = set.main.tag_name(id).unwrap().to_owned();
        assert_eq!(shader::family_of(&mut set.main, id), Ok(Family::Terrain), "{name}");
        let rm = shader::read(&mut set.main, id).unwrap();
        let s = shader::stored(Family::Terrain, &rm.picks, &rm.params, Chart::None);
        four += usize::from(s.shader.layers.len() == 4);
        for p in &s.bitmaps {
            if let Err(e) = crate::textures::texture(&mut set, &mut pages, p) {
                panic!("{name}: {p} does not pack: {e}");
            }
        }
    }
    assert_eq!(four, 4, "four materials have a fourth layer");
    let ground = shader::find(&set.main, "levels\\multi\\riverworld\\shaders\\riverworld_ground").unwrap();
    let rm = shader::read(&mut set.main, ground).unwrap();
    let s = shader::stored(Family::Terrain, &rm.picks, &rm.params, Chart::Page(0));
    assert!(s.shader.layers.iter().all(|l| l.drawn));
    let l3 = &s.shader.layers[3];
    assert_eq!(l3.maps[0], Some(h3_tags::shader::map_key("levels\\multi\\riverworld\\bitmaps\\cliff_rock_base")));
    assert_eq!(l3.transforms[0], [15.0, 30.0, 0.0, 0.0]);
    assert_eq!(l3.diffuse_coefficient, 1.0);
    assert_eq!(s.shader.blend, Some(h3_tags::shader::map_key("levels\\multi\\riverworld\\bitmaps\\cliff_snow_distant_blend")));
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_terrain_detail_normals_match_the_active_layers() {
    use crate::shader::{self, Chart};
    use h3_tags::shader::{DetailBump, Family, Halo3Shader, map_key};
    let Some(path) = iso_path() else { return };
    for (stem, material, channel, bitmap, scale) in [
        ("chill", "ground_floor", 0, r"levels\multi\riverworld\bitmaps\riverworld_metal_bump", [200.0, 700.0]),
        ("chill", "ground_darkfloor", 1, r"levels\multi\snowbound\bitmaps\snow_alt_bump", [200.0, 700.0]),
        ("riverworld", "cliff_blend", 1, r"levels\multi\riverworld\bitmaps\cliff_rock_bump_detail", [22.0, 22.0]),
        ("riverworld", "ground_snow", 3, r"levels\multi\snowbound\bitmaps\snow_alt_bump", [100.0, 200.0]),
    ] {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), stem).unwrap();
        let name = format!(r"levels\multi\{stem}\shaders\{stem}_{material}");
        let id = shader::find(&set.main, &name).unwrap();
        let rm = shader::read(&mut set.main, id).unwrap();
        let s = shader::stored(Family::Terrain, &rm.picks, &rm.params, Chart::Page(0));
        let shader = Halo3Shader::parse(&s.shader.to_bytes()).unwrap();
        assert_eq!(shader.terrain_bumps[channel], Some(DetailBump {
            map: Some(map_key(bitmap)),
            transform: [scale[0], scale[1], 0.0, 0.0],
        }), "{name}");
        assert!(s.bitmaps.iter().any(|p| p == bitmap));
    }
}

/// The first-person arms' metal (`efp_mp_arms_metal`, albedo
/// `two_change_color`) draws in the standard family with its change
/// colour map; refused, it was the placeholder grid on the sleeve.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_first_person_arms_metal_draws_in_the_standard_family() {
    use h3_tags::shader::{Albedo, Family};

    use crate::shader::{self, Chart};
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "riverworld").unwrap();
    let id = shader::find(&set.main, "objects\\characters\\masterchief\\shaders\\efp_mp_arms_metal").unwrap();
    assert_eq!(shader::family_of(&mut set.main, id), Ok(Family::Standard));
    let rm = shader::read(&mut set.main, id).unwrap();
    let s = shader::stored(Family::Standard, &rm.picks, &rm.params, Chart::None);
    assert_eq!(s.shader.albedo, Albedo::TwoChangeColor);
    assert_eq!(s.shader.second, Some(h3_tags::shader::map_key("objects\\characters\\masterchief\\fp\\bitmaps\\efp_arms_cc")));
    let mut pages = h3_map::bitmap::Pages::default();
    for p in &s.bitmaps {
        crate::textures::texture(&mut set, &mut pages, p).unwrap_or_else(|e| panic!("{p} does not pack: {e}"));
    }
}

/// The Spartan's armour the family refused before: `mp_masterchief` and
/// `lights` (`self_illum_times_diffuse`), `mp_cobra` and `mp_intruder`
/// (`four_change_color`) draw in the standard family with their change
/// colour map, and every Spartan and Elite material on Riverworld has a
/// family (docs/games/h3/notes/2026-12-06-character-materials-evidence.md).
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_spartan_s_refused_armour_draws_in_the_standard_family() {
    use h3_tags::shader::{Albedo, Family};

    use crate::shader::{self, Chart};
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "riverworld").unwrap();
    let of = |set: &mut h3_map::resource::MapSet<_>, name: &str| {
        let id = shader::find(&set.main, &format!("objects\\characters\\masterchief\\shaders\\{name}")).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(shader::family_of(&mut set.main, id), Ok(Family::Standard), "{name}");
        let rm = shader::read(&mut set.main, id).unwrap();
        shader::stored(Family::Standard, &rm.picks, &rm.params, Chart::None).shader
    };
    let chief = of(&mut set, "mp_masterchief");
    assert_eq!(chief.albedo, Albedo::TwoChangeColor);
    let glow = chief.self_illum.expect("self-illuminated");
    assert_eq!((glow.times_diffuse, glow.intensity), (Some(0.0), 2.5));
    assert_eq!(glow.maps[0], Some(h3_tags::shader::map_key("objects\\characters\\masterchief\\bitmaps\\masterchief_illum")));
    let lights = of(&mut set, "lights");
    assert_eq!((lights.self_illum.and_then(|s| s.times_diffuse), lights.blend_mode), (Some(0.0), h3_tags::shader::BlendMode::ADDITIVE));
    for name in ["mp_cobra", "mp_intruder"] {
        let s = of(&mut set, name);
        assert_eq!(s.albedo, Albedo::FourChangeColor, "{name}");
        assert!(s.second.is_some(), "{name}: its change colour map");
    }
    let m = &mut set.main;
    let rmsh = h3_map::FourCc::new("rmsh").unwrap();
    let ids: Vec<_> = m.tags_of_group(rmsh).into_iter()
        .filter(|&id| m.tag_name(id).is_some_and(|n| n.starts_with("objects\\characters\\masterchief\\") || n.starts_with("objects\\characters\\elite\\")))
        .collect();
    assert!(ids.len() > 20, "the Spartan's and the Elite's materials");
    for id in ids {
        let name = m.tag_name(id).unwrap_or("?").to_owned();
        assert!(shader::family_of(m, id).is_ok(), "{name}: {:?}", shader::family_of(m, id));
    }
}

/// The Spartan's and the Elite's materials on `$H3_UCODE_MAP` (a stem,
/// default `riverworld`): each `objects\characters\` render method with
/// its family or the category that refuses it, then, for each option set
/// refused or picking `four_change_color`, its template's `albedo`,
/// `static_per_pixel` and `static_sh` pixel shaders as text
/// (docs/games/h3/notes/2026-12-06-character-materials-evidence.md).
/// Written to `$H3_CHARACTER_UCODE_OUT` if it is set.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_character_materials_list_their_refusals_and_disassemble() {
    use crate::shader;
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let stem = std::env::var("H3_UCODE_MAP").unwrap_or_else(|_| "riverworld".into());
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), &stem).unwrap();
    let m = &mut set.main;
    let rmsh = h3_map::FourCc::new("rmsh").unwrap();
    let mut out = String::new();
    // Option set (as its picks) to the materials picking it and its pixl.
    let mut dumped: Vec<(String, Vec<String>, Option<h3_map::TagId>)> = Vec::new();
    let mut ids: Vec<_> = m.tags_of_group(rmsh).into_iter().filter(|&id| m.tag_name(id).is_some_and(|n| n.starts_with("objects\\characters\\"))).collect();
    ids.sort_by_key(|&id| m.tag_name(id).unwrap_or("").to_owned());
    for id in ids {
        let name = m.tag_name(id).unwrap_or("?").to_owned();
        let rm = shader::read(m, id).unwrap_or_else(|e| panic!("{name}: {e}"));
        let family = shader::family_of(m, id);
        let picks: Vec<String> = rm.picks.iter().map(|(c, o)| format!("{c}={o}")).collect();
        out += &format!("; {name}: {family:?}: {}\n", picks.join(" "));
        let four = rm.picks.iter().any(|(c, o)| c == "albedo" && o == "four_change_color");
        if family.is_ok() && !four {
            continue;
        }
        let key = picks.join(" ");
        if let Some(d) = dumped.iter_mut().find(|d| d.0 == key) {
            d.1.push(name);
            continue;
        }
        let t = m.read_typed(id).unwrap();
        let template = t.root.block("postprocess").and_then(|p| p.first()).and_then(|p| p.tag_ref("shader_template")).map(|r| r.datum);
        let pixl = template.and_then(|t| m.read_typed(t).ok()).and_then(|t| t.root.tag_ref("pixel_shader").map(|r| r.datum)).filter(|d| !d.is_none());
        dumped.push((key, vec![name], pixl));
    }
    for (key, names, pixl) in &dumped {
        out += &format!("\n; ===== {key}\n; materials: {}\n", names.join(", "));
        let Some(pixl) = *pixl else {
            out += "; no pixel shader\n";
            continue;
        };
        let (tag, compiled) = m.compiled_shaders(pixl).unwrap();
        for (e, ep) in h3_map::material::ENTRY_POINTS.iter().enumerate() {
            if !["albedo", "static_per_pixel", "static_sh"].contains(ep) {
                continue;
            }
            for i in h3_map::shader::pixel_entry_point(&tag, e) {
                let Some(s) = compiled[i].as_ref() else { continue };
                out += &format!("\n; ----- entry point {ep}: compiled shader {i} -----\n");
                out += &s.text(|x| m.string_id(x).map(str::to_owned)).unwrap();
            }
        }
    }
    assert!(out.contains("mp_masterchief"), "the Spartan's materials are listed");
    match std::env::var("H3_CHARACTER_UCODE_OUT") {
        Ok(p) => std::fs::write(p, &out).unwrap(),
        Err(_) => eprintln!("{out}"),
    }
}

/// The assault rifle's counter: `ones` and `tens` store their digit's
/// frame input, name `numbers_plate` as framed, and every one of its ten
/// interleaved images packs under its frame key.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_assault_rifle_counter_stores_its_frame_and_packs_every_digit() {
    use h3_tags::shader::{Family, FrameInput, frame_key, map_key};

    use crate::shader::{self, Chart};
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "riverworld").unwrap();
    let plate = "objects\\weapons\\rifle\\battle_rifle\\bitmaps\\numbers_plate";
    for (name, input) in [("ones", FrameInput::AmmunitionOnes), ("tens", FrameInput::AmmunitionTens)] {
        let rm_path = format!("objects\\weapons\\rifle\\assault_rifle\\shaders\\{name}");
        let id = shader::find(&set.main, &rm_path).unwrap_or_else(|| panic!("no {rm_path}"));
        assert_eq!(shader::family_of(&mut set.main, id), Ok(Family::Standard), "{name}");
        let rm = shader::read(&mut set.main, id).unwrap();
        let s = shader::stored(Family::Standard, &rm.picks, &rm.params, Chart::None);
        let illum = s.shader.self_illum.as_ref().expect("self-illuminated");
        assert_eq!(illum.frame, Some(input), "{name}");
        assert_eq!(illum.maps[0], Some(map_key(plate)), "{name}");
        assert_eq!(s.framed, [plate.to_owned()], "{name}");
    }
    assert_eq!(crate::textures::image_count(&mut set, plate), Ok(10));
    let mut pages = h3_map::bitmap::Pages::default();
    for i in 0..10 {
        let (t, ..) = crate::textures::image(&mut set, &mut pages, plate, i).unwrap_or_else(|e| panic!("digit {i} does not pack: {e}"));
        assert_eq!(t.key, frame_key(map_key(plate), i as u32));
        assert_eq!((t.width, t.height), (32, 32));
    }
}

/// What reads each array and cube map: Cyberdyne's two lightmap arrays are
/// the lightmap bundle's and `water_ripples` (the ripple pass's) has no
/// reader on a map with no water, the water pack's ripples on one with
/// (Valhalla); Valhalla's water method's
/// arrays and cube are the water pack's (docs/games/h3/bitmaps.md, "Arrays").
/// Shrine's `v8u8` HEV bump map packs as linear RGBA8, biased by 128.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_array_readers_and_the_v8u8_bump_pack() {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let open = |stem: &str| h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), stem).unwrap();
    let mut set = open("cyberdyne");
    let readers = crate::textures::array_readers(&mut set).unwrap();
    for array in [
        r"levels\multi\cyberdyne\cyberdyne_lightmap_cyberdyne_16f_lp_array_dxt5",
        r"levels\multi\cyberdyne\cyberdyne_lightmap_cyberdyne_16f_lp_array_intensity_dxt5",
    ] {
        assert!(readers.get(array).is_some_and(|r| r.contains("lightmap")), "{array}: {readers:?}");
    }
    assert!(!readers.contains_key(r"levels\shared\bitmaps\nature\water\water_ripples"), "{readers:?}");
    let mut set = open("riverworld");
    let readers = crate::textures::array_readers(&mut set).unwrap();
    assert!(readers.values().any(|r| r.contains("water pack")), "{readers:?}");
    assert!(readers.contains_key(r"levels\shared\bitmaps\nature\water\water_ripples"), "{readers:?}");

    let mut set = open("shrine");
    let mut pages = h3_map::bitmap::Pages::default();
    let (t, source, loss) = crate::textures::texture(&mut set, &mut pages, r"levels\multi\shrine\bitmaps\human\hev1_bump").unwrap();
    assert_eq!(source, h3_map::bitmap::Format::V8U8);
    assert_eq!((t.width, t.height, t.format, t.curve, loss), (1024, 1024, level_packs::texture_pack::Format::Rgba8, level_packs::texture_pack::Curve::Linear, None));
    // Biased: most texels' x and y sit near 128.
    let near = t.levels[0].chunks_exact(4).filter(|p| p[0].abs_diff(128) < 32 && p[1].abs_diff(128) < 32).count();
    assert!(near * 2 > t.levels[0].len() / 4, "{near} of {} texels near (128, 128)", t.levels[0].len() / 4);
}

/// The materials six maps drew as the placeholder: `plasma` (chill,
/// isolation, salvation, snowbound), `3_channel_self_illum` (snowbound),
/// `multilayer_additive` halograms (construct, salvation) and the `rmcs`
/// custom shaders (deadlock) all draw in a native family, with their maps
/// packing (docs/games/h3/materials.md, "Self-illumination options";
/// docs/games/h3/notes/2026-12-06-self-illumination-families-evidence.md).
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_self_illumination_families_and_the_custom_shaders_draw_natively() {
    use std::collections::BTreeMap;

    use h3_tags::shader::{Family, Glow};

    use crate::shader::{self, Chart};
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let plasma = |name: &'static str| (name, (Family::Standard, Some(Glow::Plasma)));
    let hologram = |name: &'static str| (name, (Family::Halogram, Some(Glow::Multilayer)));
    let want: [(&str, Vec<(&str, (Family, Option<Glow>))>); 6] = [
        (
            "chill",
            vec![
                plasma("levels\\multi\\chill\\shaders\\chill_plasma_bridgeb"),
                plasma("levels\\multi\\chill\\shaders\\cit_beam"),
                plasma("levels\\multi\\chill\\shaders\\cit_beamb"),
                plasma("levels\\multi\\chill\\shaders\\plasma_wall_a"),
                plasma("levels\\multi\\chill\\shaders\\plasma_wall_b"),
            ],
        ),
        ("construct", vec![hologram("levels\\multi\\salvation\\shaders\\holo_data_panel")]),
        (
            "deadlock",
            vec![
                ("levels\\multi\\deadlock\\shaders\\deadlock_net", (Family::Standard, None)),
                ("levels\\multi\\deadlock\\shaders\\deadlock_netb", (Family::Standard, None)),
            ],
        ),
        (
            "isolation",
            vec![
                plasma("levels\\multi\\isolation\\shaders\\plasma_wall_a"),
                plasma("levels\\multi\\isolation\\shaders\\plasma_wall_b"),
                plasma("levels\\multi\\isolation\\shaders\\plasma_wall_c"),
            ],
        ),
        (
            "salvation",
            vec![
                plasma("levels\\multi\\salvation\\shaders\\sal_floor_hallway"),
                hologram("levels\\multi\\salvation\\shaders\\holo_data_panel"),
                hologram("levels\\multi\\salvation\\shaders\\holo_glass_datascroll"),
            ],
        ),
        (
            "snowbound",
            vec![
                ("levels\\multi\\snowbound\\shaders\\cov_tech_circuits", (Family::Standard, Some(Glow::ThreeChannel))),
                ("levels\\multi\\snowbound\\shaders\\cov_tech_circuits_unlit", (Family::Standard, Some(Glow::ThreeChannel))),
                plasma("levels\\multi\\snowbound\\shaders\\plasma_spire_a"),
                plasma("levels\\multi\\snowbound\\shaders\\wispy_snow1"),
            ],
        ),
    ];
    let groups = ["rmsh", "rmhg", "rmcs"].map(|g| h3_map::FourCc::new(g).unwrap());
    let custom = h3_map::FourCc::new("rmcs").unwrap();
    for (stem, expected) in want {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), stem).unwrap();
        let mut pages = h3_map::bitmap::Pages::default();
        let mut found: BTreeMap<String, (Family, Option<Glow>)> = BTreeMap::new();
        for (name, id) in crate::structure::render_methods(&mut set, 0).unwrap() {
            let group = set.main.tag_group(id).unwrap();
            if !groups.contains(&group) {
                continue;
            }
            let rm = shader::read(&mut set.main, id).unwrap_or_else(|e| panic!("{stem}: {name}: {e}"));
            let pick = rm.picks.iter().find(|(c, _)| c == "self_illumination").map_or("", |(_, o)| o.as_str());
            if group != custom && !matches!(pick, "plasma" | "3_channel_self_illum" | "multilayer_additive") {
                continue;
            }
            let family = shader::family_of(&mut set.main, id).unwrap_or_else(|why| panic!("{stem}: {name}: no native family ({why})"));
            let s = shader::stored(family, &rm.picks, &rm.params, Chart::None);
            let glow = s.shader.self_illum.as_ref().map(|g| g.glow);
            if group == custom {
                assert!(s.shader.alpha_multiply.is_some() && s.shader.alpha_test.is_some(), "{stem}: {name}: multiply_map and alpha_test_map");
            }
            if glow == Some(Glow::Plasma) {
                assert!(s.shader.third.is_some(), "{stem}: {name}: a plasma's alpha mask map");
            }
            assert_eq!(h3_tags::shader::Halo3Shader::parse(&s.shader.to_bytes()), Some(s.shader.clone()), "{stem}: {name}");
            for p in &s.bitmaps {
                crate::textures::texture(&mut set, &mut pages, p).unwrap_or_else(|e| panic!("{stem}: {name}: {p} does not pack: {e}"));
            }
            found.insert(name.to_ascii_lowercase(), (family, glow));
        }
        let expected: BTreeMap<String, (Family, Option<Glow>)> = expected.into_iter().map(|(n, v)| (n.to_owned(), v)).collect();
        assert_eq!(found, expected, "{stem}");
    }
}

/// Xbox builtin descriptors for the campaign script tests.
pub(crate) fn disc_halo2_executable() -> Vec<u8> {
    use std::io::BufReader;
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let disc = std::env::var_os("H2_DISC")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            [
                here.join("../../../disc/halo2.iso"),
                here.join("../../../../../../disc/halo2.iso"),
            ]
            .into_iter()
            .find(|p| p.exists())
            .expect("set H2_DISC")
        });
    let mut iso = xiso::Xiso::open(BufReader::new(std::fs::File::open(disc).unwrap())).unwrap();
    let entry = iso
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| {
            e.path
                .trim_start_matches(['/', '\\'])
                .eq_ignore_ascii_case("default.xbe")
        })
        .unwrap();
    iso.read(&entry).unwrap()
}
