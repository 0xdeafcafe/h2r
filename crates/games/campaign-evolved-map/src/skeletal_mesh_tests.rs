use super::*;

fn word(out: &mut Vec<u8>, value: u32) {
    out.extend(value.to_le_bytes());
}
fn scalar(out: &mut Vec<u8>, value: f32) {
    out.extend(value.to_le_bytes());
}
fn bulk(out: &mut Vec<u8>, width: u32, bytes: &[u8]) {
    assert_eq!(bytes.len() % width as usize, 0);
    word(out, width);
    word(out, bytes.len() as u32 / width);
    out.extend(bytes);
}

fn triangle(wide: bool, variable: bool) -> Vec<u8> {
    let mut out = vec![5, 0, if wide { 4 } else { 2 }];
    let indices: Vec<_> = (0u32..3)
        .flat_map(|i| {
            if wide {
                i.to_le_bytes().to_vec()
            } else {
                (i as u16).to_le_bytes().to_vec()
            }
        })
        .collect();
    bulk(&mut out, if wide { 4 } else { 2 }, &indices);
    word(&mut out, 12);
    word(&mut out, 3);
    let mut positions = Vec::new();
    for p in [[0., 0., 0.], [100., 0., 0.], [0., 100., 0.]] {
        for v in p {
            scalar(&mut positions, v);
        }
    }
    bulk(&mut out, 12, &positions);
    out.extend([5, 0]);
    word(&mut out, 2);
    word(&mut out, 3);
    word(&mut out, u32::from(wide));
    word(&mut out, u32::from(wide));
    let tangent = if wide {
        [32767_i16, 0, 0, 32767, 0, 0, 32767, 32767]
            .into_iter()
            .flat_map(i16::to_le_bytes)
            .collect::<Vec<_>>()
    } else {
        vec![127, 0, 0, 127, 0, 0, 127, 127]
    };
    bulk(&mut out, tangent.len() as u32, &tangent.repeat(3));
    let uv: Vec<u8> = if wide {
        [0_f32, 1., 1., 0.]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect()
    } else {
        [0_u16, 0x3c00, 0x3c00, 0]
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect()
    };
    bulk(&mut out, if wide { 8 } else { 4 }, &uv.repeat(3));
    out.extend([5, 0]);
    word(&mut out, u32::from(variable));
    word(&mut out, 2);
    word(&mut out, 6);
    word(&mut out, 3);
    word(&mut out, u32::from(wide));
    word(&mut out, u32::from(wide));
    let weights = if wide {
        [0_u16, 1, 32768, 32767]
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
    } else {
        vec![0, 1, 128, 127]
    };
    bulk(&mut out, 1, &weights.repeat(3));
    out.extend([5, 0]);
    word(&mut out, if variable { 3 } else { 0 });
    let lookup = if variable {
        (0_u32..3)
            .flat_map(|i| ((i * weights.len() as u32) << 8 | 2).to_le_bytes())
            .collect::<Vec<_>>()
    } else {
        vec![]
    };
    bulk(&mut out, 4, &lookup);
    out
}

#[test]
fn campaign_evolved_cooked_skeletal_streams_keep_real_geometry_uv_sets_and_all_weights() {
    for (wide, variable) in [(false, false), (true, false), (false, true), (true, true)] {
        let bytes = triangle(wide, variable);
        let streams = read_streams(&bytes, Limits::default()).unwrap();
        assert_eq!(streams.indices, [0, 1, 2]);
        assert_eq!(streams.positions[1], [100., 0., 0.]);
        assert_eq!(streams.normals, [[0., 0., 1.]; 3]);
        assert_eq!(streams.uvs, [vec![[0., 1.]; 3], vec![[1., 0.]; 3]]);
        assert_eq!(streams.bone_weights[0].len(), 2);
        assert_eq!(streams.bone_weights[0][1].bone, 1);
        assert!(
            (streams.bone_weights[0]
                .iter()
                .map(|w| w.weight)
                .sum::<f32>()
                - 1.)
                .abs()
                < 0.0001
        );
        assert_eq!(streams.consumed, bytes.len());
    }
}

#[test]
fn campaign_evolved_discovery_validates_multiple_framings_and_has_no_asset_offsets() {
    let frame = triangle(false, false);
    let mut bytes = vec![0x77; 37];
    bytes.extend(&frame);
    bytes.extend([0x99; 5]);
    bytes.extend(&frame);
    let found = discover_streams(&bytes, Limits::default()).unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].offset, 37);
    assert_eq!(found[1].offset, 42 + frame.len());
    let budget = Limits {
        bytes: bytes.len() - 1,
        ..Limits::default()
    };
    assert!(discover_streams(&bytes, budget).is_err());
    let budget = Limits {
        candidates: 1,
        ..Limits::default()
    };
    assert!(discover_streams(&bytes, budget).is_err());
}

#[test]
fn campaign_evolved_streams_refuse_bad_indices_truncation_and_resource_exhaustion() {
    let bytes = triangle(false, false);
    for end in 0..bytes.len() {
        assert!(
            read_streams(&bytes[..end], Limits::default()).is_err(),
            "accepted prefix {end}"
        );
    }
    let mut invalid = bytes.clone();
    invalid[11..13].copy_from_slice(&3_u16.to_le_bytes());
    assert!(
        read_streams(&invalid, Limits::default())
            .unwrap_err()
            .contains("index")
    );
    assert!(
        read_streams(
            &bytes,
            Limits {
                vertices: 2,
                ..Limits::default()
            }
        )
        .is_err()
    );
    let mut invalid = bytes.clone();
    invalid[7..11].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(read_streams(&invalid, Limits::default()).is_err());
}

#[test]
fn campaign_evolved_section_bone_maps_are_checked_rather_than_assumed() {
    let streams = read_streams(&triangle(false, false), Limits::default()).unwrap();
    let section = Section {
        material: 0,
        first_index: 0,
        index_count: 3,
        first_vertex: 0,
        vertex_count: 3,
        bone_map: vec![5, 3],
    };
    let mapped = mapped_weights(&streams, std::slice::from_ref(&section), 6).unwrap();
    assert_eq!(mapped[0][0].bone, 5);
    assert_eq!(mapped[0][1].bone, 3);
    assert!(mapped_weights(&streams, std::slice::from_ref(&section), 5).is_err());
    assert!(mapped_weights(&streams, &[section.clone(), section.clone()], 6).is_err());
    assert!(mapped_weights(&streams, &[], 6).is_err());
    let mut bad = section;
    bad.bone_map.pop();
    assert!(mapped_weights(&streams, &[bad], 6).is_err());
}

#[test]
fn campaign_evolved_actual_player_stream_extents() {
    let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
        return;
    };
    let mut container =
        crate::Container::open(&std::path::PathBuf::from(paks).join("pakchunk0-Windows.utoc"))
            .unwrap();
    let path = "Meteorite/Content/Characters/spartans/default/Mesh/SK_Spartans_Default.uasset";
    let bytes = container.read_package(path).unwrap();
    let found = discover_streams(&bytes, Limits::default()).unwrap();
    assert!(
        found.len() >= 2,
        "expected two independently framed source LODs, found {}",
        found.len()
    );
    assert_eq!(found[0].offset, 242304);
    assert_eq!(found[0].streams.positions.len(), 24770);
    assert_eq!(found[0].streams.indices.len(), 125892);
    assert_eq!(found[0].streams.uvs.len(), 2);
    assert!(found[0].streams.bone_weights.iter().all(|w| !w.is_empty()));
    assert_eq!(found[0].offset + found[0].streams.consumed, 1584077);
    assert_eq!(found[1].streams.positions.len(), 6634);
    let sections = discover_sections(&bytes, &found[0], Limits::default()).unwrap();
    eprintln!(
        "source section boundary={} extension={} sections={} active_bones={}",
        sections.offset,
        sections.extension_bytes,
        sections.sections.len(),
        sections.active_bones.len()
    );
    let mapped = mapped_weights(&found[0].streams, &sections.sections, 65_536).unwrap();
    assert_eq!(mapped.len(), 24770);
}

#[test]
fn campaign_evolved_section_discovery_requires_a_unique_complete_table() {
    let frame = triangle(false, false);
    let mut table = vec![];
    word(&mut table, 1);
    table.extend([5, 1]);
    table.extend(0_u16.to_le_bytes());
    word(&mut table, 0);
    word(&mut table, 1);
    word(&mut table, 0);
    table.push(0);
    word(&mut table, 0);
    word(&mut table, 0); // Selected four-byte UE5 section extension.
    word(&mut table, 0); // Base vertex.
    word(&mut table, 0); // Cloth mappings.
    word(&mut table, 2);
    table.extend(5_u16.to_le_bytes());
    table.extend(3_u16.to_le_bytes());
    word(&mut table, 3);
    word(&mut table, 2);
    table.extend([0; 22]);
    word(&mut table, 0);
    let section_bytes = table.len();
    word(&mut table, 2);
    table.extend(3_u16.to_le_bytes());
    table.extend(5_u16.to_le_bytes());
    word(&mut table, frame.len() as u32);
    let mut bytes = vec![0x77; 9];
    bytes.extend(&table);
    let offset = bytes.len();
    bytes.extend(&frame);
    let located = Located {
        offset,
        streams: read_streams(&frame, Limits::default()).unwrap(),
    };
    let binding = discover_sections(&bytes, &located, Limits::default()).unwrap();
    assert_eq!(binding.offset, 9);
    assert_eq!(binding.extension_bytes, 4);
    assert_eq!(binding.active_bones, [3, 5]);
    assert_eq!(binding.sections[0].bone_map, [5, 3]);
    assert_eq!(
        read_sections(&table, 4, Limits::default()).unwrap().1,
        section_bytes
    );
    bytes[offset - 4..offset].copy_from_slice(&0_u32.to_le_bytes());
    assert!(discover_sections(&bytes, &located, Limits::default()).is_err());
}

#[test]
fn campaign_evolved_actual_first_person_player_streams() {
    let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
        return;
    };
    let mut container =
        crate::Container::open(&std::path::PathBuf::from(paks).join("pakchunk0-Windows.utoc"))
            .unwrap();
    let bytes = container
        .read_package(
            "Meteorite/Content/Characters/SpartansFP/default/Mesh/SK_SpartansFP_Default.uasset",
        )
        .unwrap();
    let found = discover_streams(&bytes, Limits::default()).unwrap();
    assert!(
        !found.is_empty(),
        "source first-person mesh has no supported complete native streams"
    );
    let frame = &found[0];
    let sections = discover_sections(&bytes, frame, Limits::default()).unwrap();
    let mapped = mapped_weights(&frame.streams, &sections.sections, 65_536).unwrap();
    assert_eq!(mapped.len(), frame.streams.positions.len());
    eprintln!(
        "source FP stream boundary={} end={} vertices={} indices={} UVs={} sections={} active_bones={}",
        frame.offset,
        frame.offset + frame.streams.consumed,
        frame.streams.positions.len(),
        frame.streams.indices.len(),
        frame.streams.uvs.len(),
        sections.sections.len(),
        sections.active_bones.len()
    );
}
