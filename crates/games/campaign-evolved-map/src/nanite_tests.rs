use super::*;

fn put32(b: &mut [u8], at: usize, value: u32) {
    b[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn fixture(vertices: u32, triangles: u32, masks: [[u32; 3]; 4], refs: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0; 320];
    bytes[..8].copy_from_slice(&[0x4e, 0x46, 1, 0, 0, 0, 0, 0]);
    put32(&mut bytes, 8, 1);
    put32(&mut bytes, 12, 8);
    put32(&mut bytes, 24, 204); // masks at disk + 204 = 212
    put32(&mut bytes, 28, 252); // vertex masks at 260
    put32(&mut bytes, 32, 284); // cluster's index stream at 292
    put32(&mut bytes, 68, 1); // GPU page cluster count
    put32(&mut bytes, 84, vertices);
    put32(&mut bytes, 88, triangles);
    put32(&mut bytes, 84 + 4 * 16 + 12, 4); // full leaf
    for (word, masks) in masks.into_iter().enumerate() {
        for (i, value) in masks.into_iter().enumerate() {
            put32(&mut bytes, 212 + word * 12 + i * 4, value);
        }
    }
    for (i, &reference) in refs.iter().enumerate() {
        assert!(reference < 32);
        for bit in 0..5 {
            if reference & (1 << bit) != 0 {
                let offset = i * 5 + bit;
                bytes[292 + offset / 8] |= 1 << (offset % 8);
            }
        }
    }
    bytes
}

#[test]
fn source_strip_turns_and_backward_references_preserve_winding() {
    let bytes = fixture(
        8,
        7,
        [[1, 0b11000, 0b1000000], [0; 3], [0; 3], [0; 3]],
        &[3],
    );
    let page = decode_page(&bytes).unwrap();
    assert_eq!(
        page.clusters[0].triangles,
        vec![
            [0, 1, 2],
            [0, 2, 3],
            [0, 3, 4],
            [3, 5, 4],
            [3, 6, 5],
            [5, 6, 7],
            [4, 5, 7],
        ]
    );
    assert_eq!(page.clusters[0].flags, 4);
    assert_eq!(page.clusters[0].vertex_count, 8);
    assert_eq!(page.disk_header_offset, 8);
    assert_eq!(page.gpu_header_offset, 68);
    check_gpu_equations(&bytes, &page);
}

#[test]
fn start_triangles_encode_zero_through_three_prior_vertices() {
    let bytes = fixture(
        6,
        4,
        [[0b1111, 0b1100, 0b1010], [0; 3], [0; 3], [0; 3]],
        &[1, 2, 1, 5, 4, 3],
    );
    let page = decode_page(&bytes).unwrap();
    assert_eq!(
        page.clusters[0].triangles,
        vec![[0, 1, 2], [1, 3, 4], [2, 3, 5], [0, 1, 2]]
    );
    check_gpu_equations(&bytes, &page);
}

#[test]
fn strip_word_prefixes_are_checked_against_decoded_vertices() {
    let mut bytes = fixture(99, 33, [[u32::MAX, 0, 0], [1, 0, 0], [0; 3], [0; 3]], &[]);
    put32(&mut bytes, 32 + 32, 96);
    let page = decode_page(&bytes).unwrap();
    assert_eq!(page.clusters[0].triangles[32], [96, 97, 98]);
    check_gpu_equations(&bytes, &page);
    put32(&mut bytes, 32 + 32, 95);
    assert!(decode_page(&bytes).unwrap_err().contains("prefix counts"));
}

#[test]
fn logical_vertex_references_remain_explicit_without_inventing_positions() {
    let mut bytes = fixture(3, 1, [[1, 0, 0], [0; 3], [0; 3], [0; 3]], &[]);
    put32(&mut bytes, 16, 1); // page reference count
    put32(&mut bytes, 32 + 24, 1); // cluster reference count
    bytes[260] = 4; // logical vertex two is referenced
    let page = decode_page(&bytes).unwrap();
    assert_eq!(page.clusters[0].referenced_vertices, 1);
    assert_eq!(page.clusters[0].triangles, vec![[0, 1, 2]]);
    bytes[260] |= 8;
    assert!(
        decode_page(&bytes)
            .unwrap_err()
            .contains("reference mask exceeds")
    );
}

#[test]
fn invalid_pages_and_reference_underflow_are_refused() {
    let bytes = fixture(3, 1, [[1, 0, 0], [0; 3], [0; 3], [0; 3]], &[]);
    for at in [0, 4, 7, 8, 32, 68, 100, 211, 259, 291] {
        assert!(decode_page(&bytes[..at]).is_err());
    }
    let mut bad = bytes.clone();
    bad[0] = 0;
    assert!(decode_page(&bad).unwrap_err().contains("magic"));
    let mut bad = bytes;
    put32(&mut bad, 212, 0);
    assert!(
        decode_page(&bad)
            .unwrap_err()
            .contains("must begin with a start")
    );
    let bytes = fixture(3, 1, [[1, 1, 1], [0; 3], [0; 3], [0; 3]], &[0, 0, 0]);
    assert!(decode_page(&bytes).unwrap_err().contains("precedes"));
}

// Independent, random-access GPU strip equations from the Apache-2.0
// CUE4Parse FCluster.GetTriangleIndices format reference cited by nanite.rs.
// This comparison catches sequential strip edge/turn mistakes on real pages.
fn gpu_triangle(
    bytes: &[u8],
    index: usize,
    masks: [u32; 3],
    triangle: u32,
    previous_refs: u32,
    previous_new: u32,
) -> [u16; 3] {
    let bit = triangle & 31;
    let [s, l, w] = masks;
    let flag = |mask: u32, bit: u32| -> i64 { -i64::from((mask >> (bit & 31)) & 1) };
    let lower = |bit: u32| -> u32 { (1u32 << bit).wrapping_sub(1) };
    let before = lower(bit);
    let sl = s & l;
    let head_refs = (sl | !s) & w;
    let refs = i64::from(previous_refs)
        + i64::from((sl & before).count_ones() * 2 + (w & before).count_ones());
    let new = i64::from(previous_new) + i64::from((s & before).count_ones() * 2 + bit)
        - (refs - i64::from(previous_refs));
    let start = flag(s, bit);
    let left = flag(l, bit);
    let reference = flag(w, bit);
    let fetch = |at: i64| -> i64 {
        assert!(at >= 0);
        i64::from(bits5(bytes, index, at as usize * 5).unwrap())
    };
    let mut triangle = if start != 0 {
        let count = -((left << 1) + reference);
        let mut next = new;
        let mut ref_index = refs;
        std::array::from_fn(|i| {
            if (i as i64) < count {
                let result = new - 1 - fetch(ref_index);
                ref_index += 1;
                result
            } else {
                let result = next;
                next += 1;
                result
            }
        })
    } else {
        let previous_bit = bit.wrapping_sub(1);
        let previous_start = flag(s, previous_bit);
        let previous_head = flag(head_refs, previous_bit);
        let previous_start_new = previous_start
            & (3 - ((((l >> (previous_bit & 31)) & 1) * 2) | ((w >> (previous_bit & 31)) & 1)))
                as i64;
        let y = if previous_head != 0 {
            new - 1 + previous_start_new - fetch(refs - 1)
        } else {
            new - 1
        };
        let z = if reference != 0 {
            new - 1 - fetch(refs)
        } else {
            new
        };
        let search = (s | (l ^ left as u32)) & before;
        assert_ne!(search, 0);
        let found = 31 - search.leading_zeros();
        let found_start = flag(s, found);
        let before_found = lower(found);
        let found_refs = i64::from(previous_refs)
            + i64::from((sl & before_found).count_ones() * 2 + (w & before_found).count_ones());
        let found_new = i64::from(previous_new)
            + i64::from((s & before_found).count_ones() * 2 + found)
            - (found_refs - i64::from(previous_refs));
        let found_ref_count = i64::from(((l >> found) & 1) * 2 + ((w >> found) & 1));
        let ref_before_found = (head_refs >> (found.wrapping_sub(1) & 31)) & 1;
        let need_ref = if found_start != 0 {
            found_ref_count >= 1 - left
        } else {
            ref_before_found != 0
        };
        let x = if need_ref {
            let read_offset = if found_start != 0 { left } else { 1 };
            found_new - 1 - fetch(found_refs - read_offset)
        } else {
            found_new
                + if found_start != 0 {
                    left & i64::from(found_ref_count == 0)
                } else {
                    -1
                }
        };
        if left != 0 { [x, z, y] } else { [x, y, z] }
    };
    if triangle[1] < triangle[0].min(triangle[2]) {
        triangle.rotate_left(1);
    } else if triangle[2] < triangle[0].min(triangle[1]) {
        triangle.rotate_left(2);
    }
    triangle.map(|v| u16::try_from(v).unwrap())
}

fn check_gpu_equations(bytes: &[u8], page: &Page) {
    let disk = page.disk_header_offset;
    let mask_base = disk + u32le(bytes, disk + 16).unwrap() as usize;
    for (cluster, decoded) in page.clusters.iter().enumerate() {
        let header = disk + DISK_HEADER + cluster * CLUSTER_DISK_HEADER;
        let refs = u32le(bytes, header + 28).unwrap();
        let new = u32le(bytes, header + 32).unwrap();
        let index = disk + u32le(bytes, header).unwrap() as usize;
        for (triangle, expected) in decoded.triangles.iter().enumerate() {
            let word = triangle / 32;
            let masks = std::array::from_fn(|i| {
                u32le(bytes, mask_base + cluster * 48 + word * 12 + i * 4).unwrap()
            });
            let prev = |value| {
                if word == 0 {
                    0
                } else {
                    (value >> ((word - 1) * 10)) & 0x3ff
                }
            };
            assert_eq!(
                gpu_triangle(bytes, index, masks, triangle as u32, prev(refs), prev(new)),
                *expected,
                "cluster {cluster}, triangle {triangle}"
            );
        }
    }
}

#[test]
fn installed_assault_rifle_streaming_page_matches_the_gpu_strip_equations() {
    let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
        return;
    };
    let mut container =
        crate::Container::open(&std::path::Path::new(&paks).join("pakchunk0-Windows.utoc"))
            .unwrap();
    let bytes = container.read_package("Meteorite/Content/Weapons/rifle/AssaultRifle/default/Mesh/SM_AssaultRifle_GunBody_M_Default.ubulk").unwrap();
    let page = decode_page(&bytes).unwrap();
    assert_eq!(page.clusters.len(), 41);
    assert_eq!(page.clusters[0].vertex_count, 216);
    assert_eq!(page.clusters[0].referenced_vertices, 53);
    assert_eq!(page.clusters[0].triangles.len(), 127);
    check_gpu_equations(&bytes, &page);
}

fn geometry_fixture() -> Vec<u8> {
    let mut bytes = vec![0; 800];
    bytes[..8].copy_from_slice(&[0x4e, 0x46, 1, 0, 0, 0, 0, 0]);
    put32(&mut bytes, 8, 1);
    put32(&mut bytes, 12, 9); // eight cluster float4s plus UV range
    put32(&mut bytes, 24, 220); // masks at 228
    put32(&mut bytes, 28, 268); // vertex masks at 276
    put32(&mut bytes, 32, 300); // empty reference-index stream at 308
    for (offset, value) in [(12, 312), (16, 504), (20, 692)] {
        put32(&mut bytes, 32 + offset, value);
    }
    put32(&mut bytes, 68, 1);
    put32(&mut bytes, 84, 3);
    put32(&mut bytes, 88, 1);
    put32(&mut bytes, 92, u32::from_le_bytes([10, 20, 30, 40]));
    put32(&mut bytes, 96, 0x4444);
    put32(
        &mut bytes,
        84 + 16 + 12,
        (20 << 3) | (1 << 9) | (1 << 14) | (8 << 24) | (6 << 28),
    );
    for (lane, values) in [(3, [0.5f32, 0.5, 0.0]), (4, [0.5, 0.5, 0.0])] {
        for (axis, value) in values.into_iter().enumerate() {
            put32(&mut bytes, 84 + lane * 16 + axis * 4, value.to_bits());
        }
    }
    put32(&mut bytes, 84 + 4 * 16 + 12, 4);
    put32(
        &mut bytes,
        84 + 5 * 16 + 4,
        144 | (1 << 22) | (1 << 24) | (1 << 27),
    );
    put32(&mut bytes, 84 + 5 * 16 + 12, 2); // material two, one triangle
    put32(&mut bytes, 212, (0x80000 << 5) | 15);
    put32(&mut bytes, 216, (0x80000 << 5) | 15);
    put32(&mut bytes, 228, 1); // start triangle, three new vertices
    bytes[320..329].copy_from_slice(&[1, 1, 0, 2, 0, 0, 1, 2, 0]); // xyz delta planes
    bytes[329..335].copy_from_slice(&[255, 255, 0, 0, 0, 0]); // oct normal (128,128)
    // tangent angle/sign is zero, so its plane at335..338 stays zero
    bytes[338..350].copy_from_slice(&[2, 2, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0]);
    // UVs: (0,0), (1,0), (0,1). Delta-coded 15-bit fractional floats.
    let uv_codes = [0u32, 0, 32768, 0, 32767, 32768];
    for (i, code) in uv_codes.into_iter().enumerate() {
        bytes[350 + i] = code as u8;
        bytes[512 + i] = (code >> 8) as u8;
    }
    bytes
}

#[test]
fn source_vertex_planes_decode_positions_normals_tangents_color_uv_and_materials() {
    let page = decode_geometry_page(&geometry_fixture(), Version::Ue55).unwrap();
    let cluster = &page.clusters[0];
    assert_eq!(cluster.triangle_materials, vec![2]);
    for (i, expected) in [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
        .into_iter()
        .enumerate()
    {
        let VertexData::Local(vertex) = &cluster.vertices[i] else {
            panic!("local source vertex")
        };
        assert_eq!(vertex.position, expected);
        assert_eq!(vertex.color, [11, 21, 31, 41]);
        assert_eq!(vertex.uvs, vec![[expected[0], expected[1]]]);
        assert!(vertex.normal[2] > 0.9999);
        let tangent = vertex.tangent.unwrap();
        let dot = vertex
            .normal
            .iter()
            .zip(tangent)
            .map(|(a, b)| a * b)
            .sum::<f32>();
        assert!(dot.abs() < 0.0001);
        assert_eq!(tangent[3], 1.0);
    }
}

#[test]
fn uv_floats_preserve_negative_and_udim_coordinates() {
    assert_eq!(decode_uv(0x80000), 0.0);
    assert_eq!(decode_uv(0x84000), 1.0);
    assert_eq!(decode_uv(0x88000), 2.0);
    assert_eq!(decode_uv(0x7bfff), -1.0);
}

#[test]
fn material_tables_refuse_holes_and_overlaps() {
    let mut bytes = vec![0; 12];
    put32(&mut bytes, 0, 1 << 8 | 3 << 16);
    put32(&mut bytes, 4, 1 | 2 << 8 | 4 << 16);
    let encoding = 0xfe00_0000 | (1 << 19);
    assert_eq!(materials(&bytes, 0, encoding, 3).unwrap(), vec![3, 4, 4]);
    put32(&mut bytes, 4, 2 | 1 << 8 | 4 << 16);
    assert!(
        materials(&bytes, 0, encoding, 3)
            .unwrap_err()
            .contains("cover")
    );
    put32(&mut bytes, 4, 2 << 8 | 4 << 16);
    assert!(
        materials(&bytes, 0, encoding, 3)
            .unwrap_err()
            .contains("overlapping")
    );
}

#[test]
fn attribute_layout_refuses_unsupported_skinning_and_truncated_streams() {
    let mut bytes = geometry_fixture();
    let metadata = u32le(&bytes, 84 + 5 * 16 + 4).unwrap();
    put32(&mut bytes, 84 + 5 * 16 + 4, metadata | (1 << 23));
    assert!(
        decode_geometry_page(&bytes, Version::Ue55)
            .unwrap_err()
            .contains("skinned")
    );
    let bytes = geometry_fixture();
    assert!(
        decode_geometry_page(&bytes[..516], Version::Ue55)
            .unwrap_err()
            .contains("truncated")
    );
}

#[test]
fn cross_page_reference_resolution_uses_resource_ids_and_recipient_precision() {
    let source = decode_geometry_page(&geometry_fixture(), Version::Ue55).unwrap();
    let mut recipient = source.clone();
    recipient.clusters[0].position_precision = 1;
    recipient.clusters[0].vertices[0] = VertexData::Reference(VertexReference {
        dependency: 1,
        cluster: 0,
        vertex: 1,
    });
    let pages = [
        ResourcePage {
            id: 12,
            dependencies: vec![7],
            geometry: recipient,
        },
        ResourcePage {
            id: 7,
            dependencies: vec![],
            geometry: source,
        },
    ];
    let resolved = resolve_pages(&pages).unwrap();
    assert_eq!(resolved[0].id, 12);
    assert_eq!(resolved[0].clusters[0].vertices[0].raw_position, [1, 0, 0]);
    assert_eq!(
        resolved[0].clusters[0].vertices[0].position,
        [0.5, 0.0, 0.0]
    );
    assert_eq!(resolved[0].clusters[0].vertices[0].uvs, vec![[1.0, 0.0]]);
    assert!(
        resolve_pages(&pages[..1])
            .unwrap_err()
            .contains("missing Nanite dependency page 7")
    );
}

#[test]
fn local_references_resolve_and_cycles_are_refused() {
    let mut page = decode_geometry_page(&geometry_fixture(), Version::Ue55).unwrap();
    page.clusters[0].vertices[0] = VertexData::Reference(VertexReference {
        dependency: 0,
        cluster: 0,
        vertex: 1,
    });
    let mut pages = [ResourcePage {
        id: 0,
        dependencies: vec![],
        geometry: page,
    }];
    assert_eq!(
        resolve_pages(&pages).unwrap()[0].clusters[0].vertices[0].position,
        [1.0, 0.0, 0.0]
    );
    pages[0].geometry.clusters[0].vertices[1] = VertexData::Reference(VertexReference {
        dependency: 0,
        cluster: 0,
        vertex: 0,
    });
    assert!(resolve_pages(&pages).unwrap_err().contains("cyclic"));
}

#[test]
fn installed_assault_rifle_page_decodes_real_vertex_attributes() {
    let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
        return;
    };
    let mut container =
        crate::Container::open(&std::path::Path::new(&paks).join("pakchunk0-Windows.utoc"))
            .unwrap();
    let bytes = container.read_package("Meteorite/Content/Weapons/rifle/AssaultRifle/default/Mesh/SM_AssaultRifle_GunBody_M_Default.ubulk").unwrap();
    let page = decode_geometry_page(&bytes, Version::Ue55).unwrap();
    assert_eq!(page.clusters.len(), 41);
    let mut locals = 0;
    let mut refs = 0;
    for (cluster, topology) in page.clusters.iter().zip(&page.topology.clusters) {
        assert_eq!(cluster.triangle_materials.len(), topology.triangles.len());
        for vertex in &cluster.vertices {
            match vertex {
                VertexData::Reference(_) => refs += 1,
                VertexData::Local(vertex) => {
                    locals += 1;
                    assert!(
                        vertex
                            .position
                            .iter()
                            .chain(&vertex.normal)
                            .all(|v| v.is_finite())
                    );
                    assert_eq!(vertex.uvs.len(), 3);
                    assert!(vertex.uvs.iter().flatten().all(|v| v.is_finite()));
                    let norm = vertex.normal.iter().map(|n| n * n).sum::<f32>();
                    assert!((norm - 1.0).abs() < 0.0001);
                    for axis in 0..3 {
                        let delta = (vertex.position[axis] - cluster.bounds_center[axis]).abs();
                        assert!(
                            delta <= cluster.bounds_extent[axis] + 0.03,
                            "source position {:?} outside {:?} +/- {:?}",
                            vertex.position,
                            cluster.bounds_center,
                            cluster.bounds_extent
                        );
                    }
                }
            }
        }
    }
    assert!(locals > 0);
    assert_eq!(refs, 1975);
}
