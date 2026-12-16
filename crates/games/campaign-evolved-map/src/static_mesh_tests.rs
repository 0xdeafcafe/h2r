use super::*;

fn word(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend(value.to_le_bytes());
}
fn real(bytes: &mut Vec<u8>, value: f32) {
    word(bytes, value.to_bits());
}
fn bulk(bytes: &mut Vec<u8>, width: u32, data: &[u8]) {
    word(bytes, width);
    word(bytes, data.len() as u32 / width);
    bytes.extend(data);
}
fn index(bytes: &mut Vec<u8>, wide: bool, indices: &[u32]) {
    word(bytes, u32::from(wide));
    let mut raw = Vec::new();
    for &value in indices {
        if wide {
            raw.extend(value.to_le_bytes());
        } else {
            raw.extend((value as u16).to_le_bytes());
        }
    }
    bulk(bytes, 1, &raw);
    word(bytes, 0);
}

fn lod(
    vertices: usize,
    indices: &[u32],
    wide: bool,
    full_uv: bool,
    high_tangent: bool,
    colors: bool,
) -> Vec<u8> {
    let mut bytes = vec![5, 0];
    word(&mut bytes, 1); // native sections
    for value in [
        2,
        0,
        indices.len() as u32 / 3,
        0,
        vertices as u32 - 1,
        1,
        1,
        0,
        1,
        1,
    ] {
        word(&mut bytes, value);
    }
    real(&mut bytes, 0.0);
    word(&mut bytes, 0);
    word(&mut bytes, 1);
    word(&mut bytes, 0);
    bytes.extend([5, 0]); // buffer strip flags
    word(&mut bytes, 12);
    word(&mut bytes, vertices as u32);
    let mut positions = Vec::new();
    for vertex in 0..vertices {
        for component in [vertex as f32, vertex as f32 * -0.5, 2.0] {
            real(&mut positions, component);
        }
    }
    bulk(&mut bytes, 12, &positions);
    bytes.extend([5, 0]);
    word(&mut bytes, 1);
    word(&mut bytes, vertices as u32);
    word(&mut bytes, u32::from(full_uv));
    word(&mut bytes, u32::from(high_tangent));
    let mut tangents = Vec::new();
    for _ in 0..vertices {
        if high_tangent {
            for value in [32767i16, 0, 0, 32767, 0, 0, 32767, -32767] {
                tangents.extend(value.to_le_bytes());
            }
        } else {
            tangents.extend([127, 0, 0, 127, 0, 0, 127, 127]);
        }
    }
    let tangent_width = if high_tangent { 16 } else { 8 };
    bulk(&mut bytes, tangent_width, &tangents);
    let mut uvs = Vec::new();
    for vertex in 0..vertices {
        if full_uv {
            real(&mut uvs, vertex as f32);
            real(&mut uvs, -1.0);
        } else {
            uvs.extend(0x3c00u16.to_le_bytes());
            uvs.extend(0xbc00u16.to_le_bytes());
        }
    }
    let uv_width = if full_uv { 8 } else { 4 };
    bulk(&mut bytes, uv_width, &uvs);
    bytes.extend([5, 0]);
    word(&mut bytes, if colors { 4 } else { 0 });
    word(&mut bytes, if colors { vertices as u32 } else { 0 });
    if colors {
        bulk(&mut bytes, 4, &[5, 10, 20, 255].repeat(vertices));
    }
    index(&mut bytes, wide, indices);
    for _ in 0..3 {
        index(&mut bytes, false, &[]);
    }
    bulk(&mut bytes, 1, &[]); // ray tracing bulk array
    for _ in 0..2 {
        word(&mut bytes, 0);
        word(&mut bytes, 0);
        real(&mut bytes, 0.0);
    }
    let raw_bytes = vertices
        * (12 + tangent_width as usize + uv_width as usize + if colors { 4 } else { 0 })
        + indices.len() * if wide { 4 } else { 2 };
    for value in [raw_bytes as u32, 0, 0] {
        word(&mut bytes, value);
    }
    bytes
}

fn native(two: bool) -> Vec<u8> {
    let mut bytes = Vec::new();
    word(&mut bytes, if two { 2 } else { 1 });
    bytes.extend(lod(4, &[0, 1, 2, 2, 1, 3], true, true, true, true));
    if two {
        bytes.extend(lod(3, &[0, 1, 2], false, false, false, false));
    }
    bytes
}

fn zen(native: &[u8]) -> (ZenPackage, Vec<u8>) {
    let payload = [vec![0xd3; 11], native.to_vec(), vec![0x31; 13]].concat();
    let bytes = payload;
    let zen = ZenPackage {
        name: "InventedMesh".into(),
        names: vec![],
        imports: vec![],
        export_hashes: vec![],
        exports: vec![crate::ExportEntry {
            name: "Mesh".into(),
            number: 0,
            outer: crate::ObjectIndex { raw: u64::MAX },
            class: crate::ObjectIndex { raw: u64::MAX },
            super_: crate::ObjectIndex { raw: u64::MAX },
            template: crate::ObjectIndex { raw: u64::MAX },
            serial_offset: 0,
            serial_size: bytes.len() as u64,
        }],
        bundle: vec![],
        imported_package_ids: vec![],
        header_size: 0,
    };
    (zen, bytes)
}

#[test]
fn full_native_lod_array_preserves_finest_geometry_and_source_attributes() {
    let native = native(true);
    let (zen, bytes) = zen(&native);
    let mesh = read(&zen, &bytes, 0).unwrap();
    assert_eq!(
        (mesh.offset, mesh.consumed, mesh.lod, mesh.lod_count),
        (11, native.len(), 0, 2)
    );
    assert_eq!(mesh.positions.len(), 4);
    assert_eq!(mesh.indices, [0, 1, 2, 2, 1, 3]);
    assert_eq!(mesh.positions[1], [1.0, -0.5, 2.0]);
    assert_eq!(mesh.normals[1], [0.0, 0.0, 1.0]);
    assert_eq!(mesh.tangents[1], [1.0, 0.0, 0.0, -1.0]);
    assert_eq!(mesh.uvs[0][1], [1.0, -1.0]);
    assert_eq!(mesh.colors.as_ref().unwrap()[1], [20, 10, 5, 255]);
    assert_eq!(
        mesh.sections,
        vec![Section {
            material: 2,
            first_index: 0,
            index_count: 6,
            min_vertex: 0,
            max_vertex: 3
        }]
    );
}

#[test]
fn half_uv_and_eight_bit_tangents_are_native_data() {
    let mut bytes = vec![];
    word(&mut bytes, 1);
    bytes.extend(lod(3, &[0, 1, 2], false, false, false, false));
    let mesh = read_array(&bytes, 0).unwrap();
    assert_eq!(mesh.uvs[0][2], [1.0, -1.0]);
    assert_eq!(mesh.tangents[0], [1.0, 0.0, 0.0, 1.0]);
    assert!(mesh.colors.is_none());
}

#[test]
fn native_discovery_refuses_ambiguity_truncation_and_bad_gpu_sizes() {
    let native = native(false);
    let (zen, bytes) = zen(&[native.clone(), native.clone()].concat());
    assert!(read(&zen, &bytes, 0).unwrap_err().contains("ambiguous"));
    for end in [0, 4, 22, 100, native.len() - 1] {
        assert!(read_array(&native[..end], 0).is_err());
    }
    let mut bytes = native;
    let at = bytes.len() - 12;
    bytes[at..at + 4].copy_from_slice(&0u32.to_le_bytes());
    assert!(
        read_array(&bytes, 0)
            .unwrap_err()
            .contains("buffer-size trailer")
    );
}

#[test]
fn invalid_source_indices_sections_and_external_lods_are_refused() {
    let mut bytes = vec![];
    word(&mut bytes, 1);
    bytes.extend(lod(3, &[0, 1, 9], false, false, false, false));
    assert!(read_array(&bytes, 0).unwrap_err().contains("index exceeds"));
    let mut bytes = native(false);
    // Section max vertex is a real native field, not a guessed allocation bound.
    bytes[26..30].copy_from_slice(&0u32.to_le_bytes());
    assert!(read_array(&bytes, 0).is_err());
    let mut bytes = native(false);
    bytes[58..62].copy_from_slice(&0u32.to_le_bytes()); // bInlined
    assert!(read_array(&bytes, 0).unwrap_err().contains("external"));
}

#[test]
fn installed_declared_glass_and_screen_use_original_inline_lod_geometry() {
    let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
        return;
    };
    let mut container =
        crate::Container::open(&std::path::Path::new(&paks).join("pakchunk0-Windows.utoc"))
            .unwrap();
    for (name, vertices, triangles) in [
        (
            "Meteorite/Content/Weapons/rifle/Shotgun/default/Meshes/SM_Shotgun_Glass_HandleJnt_M_Default.uasset",
            179,
            Some(320),
        ),
        (
            "Meteorite/Content/Weapons/rifle/SniperRifle/default/Mesh/SM_SniperRifle_Screen_GunBody_M_Default.uasset",
            61,
            Some(66),
        ),
    ] {
        let bytes = container.read_package(name).unwrap();
        let zen = ZenPackage::read(&bytes).unwrap();
        let candidates = (0..zen.exports.len())
            .filter_map(|index| read(&zen, &bytes, index).ok())
            .collect::<Vec<_>>();
        assert_eq!(
            candidates.len(),
            1,
            "{name}: expected one validated native LOD export"
        );
        let mesh = &candidates[0];
        assert_eq!(mesh.positions.len(), vertices);
        if let Some(triangles) = triangles {
            assert_eq!(mesh.indices.len() / 3, triangles);
        }
        assert_eq!(mesh.lod, 0);
        assert!(
            mesh.indices
                .iter()
                .all(|&i| (i as usize) < mesh.positions.len())
        );
        eprintln!(
            "{name}: LOD {}/{}, {} vertices, {} triangles, {} source sections, {} UV channels",
            mesh.lod,
            mesh.lod_count,
            mesh.positions.len(),
            mesh.indices.len() / 3,
            mesh.sections.len(),
            mesh.uvs.len()
        );
    }
}
