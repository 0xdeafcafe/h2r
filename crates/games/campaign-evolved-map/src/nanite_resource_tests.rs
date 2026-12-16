use super::*;

fn put(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}
fn word(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend(value.to_le_bytes());
}
fn array(bytes: &mut Vec<u8>, values: &[u32]) {
    word(bytes, values.len() as u32);
    for &value in values {
        word(bytes, value);
    }
}

fn page(leaf: bool) -> Vec<u8> {
    let mut bytes = vec![0; 800];
    bytes[..8].copy_from_slice(&[0x4e, 0x46, 1, 0, 0, 0, 0, 0]);
    for (offset, value) in [
        (8, 1),
        (12, 8),
        (24, 220),
        (28, 268),
        (32, 300),
        (44, 312),
        (48, 504),
        (52, 692),
        (68, 1),
        (84, 3),
        (88, 1),
        (92, u32::MAX),
    ] {
        put(&mut bytes, offset, value);
    }
    put(
        &mut bytes,
        112,
        (20 << 3) | (1 << 9) | (1 << 14) | (8 << 24),
    );
    for lane in [3, 4] {
        for axis in 0..2 {
            put(&mut bytes, 84 + lane * 16 + axis * 4, 0.5f32.to_bits());
        }
    }
    bytes[84 + 3 * 16 + 14..84 + 3 * 16 + 16]
        .copy_from_slice(&(if leaf { 0xbc00u16 } else { 0x3c00 }).to_le_bytes());
    put(&mut bytes, 84 + 4 * 16 + 12, if leaf { 4 } else { 1 });
    put(&mut bytes, 84 + 5 * 16 + 12, 2);
    put(&mut bytes, 228, 1);
    bytes[320..329].copy_from_slice(&[1, 1, 0, 2, 0, 0, 1, 2, 0]);
    bytes[329..335].copy_from_slice(&[255, 255, 0, 0, 0, 0]);
    bytes
}

fn resource(streaming: bool) -> (Vec<u8>, Vec<u8>, Vec<StreamRegion>) {
    let root = page(!streaming);
    let leaf = page(true);
    let mut bytes = vec![5, 0]; // exact supported global/class strip flags
    word(&mut bytes, 0);
    word(&mut bytes, if streaming { 0 } else { u32::MAX });
    word(&mut bytes, root.len() as u32);
    bytes.extend(root);
    word(&mut bytes, if streaming { 2 } else { 1 });
    // Root row, then the streamable row. Root/stream offsets have distinct origins.
    for i in 0..if streaming { 2 } else { 1 } {
        for value in [0, 800, 792, 0] {
            word(&mut bytes, value);
        }
        bytes.extend((if i == 0 { 0u16 } else { 1 }).to_le_bytes());
        bytes.extend([1, if i == 0 { 0 } else { 1 }]);
    }
    word(&mut bytes, 1);
    bytes.extend([0; 208]);
    array(&mut bytes, &[0]);
    array(&mut bytes, if streaming { &[0] } else { &[] });
    word(&mut bytes, 0); // imposter atlas
    for value in [1, 0, 8, 1, 3] {
        word(&mut bytes, value);
    }
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(0u16.to_le_bytes());
    word(&mut bytes, if streaming { 2 } else { 1 });
    let mut bulk = vec![0xd3; 5];
    bulk.extend(leaf);
    let regions = vec![StreamRegion {
        offset: 5,
        size: 800,
        flags: 0x10501,
        cooked_index: 0,
    }];
    (bytes, bulk, regions)
}

fn package(native: &[u8], regions: &[StreamRegion]) -> (ZenPackage, Vec<u8>) {
    let names = ["None", "InventedMesh"];
    let mut bytes = vec![0; 0x34];
    word(&mut bytes, names.len() as u32);
    word(
        &mut bytes,
        names.iter().map(|n| n.len()).sum::<usize>() as u32,
    );
    bytes.extend(0u64.to_le_bytes());
    bytes.extend([0; 16]);
    for name in names {
        bytes.extend([0, name.len() as u8]);
    }
    for name in names {
        bytes.extend(name.as_bytes());
    }
    let pad = (8 - (bytes.len() + 8) % 8) % 8;
    bytes.extend((pad as u64).to_le_bytes());
    bytes.extend(vec![0; pad]);
    bytes.extend((regions.len() as u64 * 32).to_le_bytes());
    for region in regions {
        bytes.extend(region.offset.to_le_bytes());
        bytes.extend(u64::MAX.to_le_bytes());
        bytes.extend(region.size.to_le_bytes());
        word(&mut bytes, region.flags);
        bytes.extend([region.cooked_index, 0, 0, 0]);
    }
    let hashes = bytes.len();
    let exports = hashes;
    let mut export = vec![0; 72];
    put(&mut export, 16, 1);
    let mut payload = vec![0xd3; 13]; // arbitrary property/native prefix
    payload.extend(native);
    payload.extend([0x31; 17]); // the enclosing StaticMesh has later native data
    export[8..16].copy_from_slice(&(payload.len() as u64).to_le_bytes());
    bytes.extend(export);
    let bundles = bytes.len();
    word(&mut bytes, 0);
    word(&mut bytes, 1);
    let graph = bytes.len();
    word(&mut bytes, 0);
    let header = bytes.len();
    for (offset, value) in [
        (4, header),
        (8, 1),
        (0x18, hashes),
        (0x1c, hashes),
        (0x20, exports),
        (0x24, bundles),
        (0x28, graph),
        (0x2c, graph),
        (0x30, graph),
    ] {
        put(&mut bytes, offset, value as u32);
    }
    bytes.extend(payload);
    (ZenPackage::read(&bytes).unwrap(), bytes)
}

#[test]
fn native_resource_loads_exact_pages_and_emits_full_detail_without_parent_overlap() {
    let (native, bulk, regions) = resource(true);
    let (zen, bytes) = package(&native, &regions);
    let resource = CookedNanite::read(&zen, &bytes, 0).unwrap();
    assert_eq!(resource.resource_offset, 13);
    assert_eq!(resource.consumed, native.len());
    assert_eq!(resource.pages.len(), 2);
    assert_eq!(resource.pages[1].dependencies, vec![0]);
    assert_eq!(resource.stream, Some(regions[0].clone()));
    let pages = resource.resource_pages(&bulk).unwrap();
    assert_eq!(pages.iter().map(|p| p.id).collect::<Vec<_>>(), vec![0, 1]);
    let mesh = resource.decode(&bulk).unwrap();
    assert_eq!(mesh.triangles, 1);
    assert_eq!(mesh.clusters.len(), 1);
    assert_eq!((mesh.clusters[0].page, mesh.clusters[0].cluster), (1, 0));
    assert_eq!(
        mesh.clusters[0].geometry.vertices[1].position,
        [1.0, 0.0, 0.0]
    );
    assert_eq!(
        mesh.material_sections,
        vec![MaterialSection {
            material: 2,
            ranges: vec![SectionRange {
                leaf_cluster: 0,
                triangle_start: 0,
                triangle_count: 1
            }]
        }]
    );
}

#[test]
fn root_only_resources_need_no_external_bulk_stream() {
    let (native, _, _) = resource(false);
    let (zen, bytes) = package(&native, &[]);
    let resource = CookedNanite::read(&zen, &bytes, 0).unwrap();
    assert!(resource.stream.is_none());
    assert_eq!(resource.decode(&[]).unwrap().clusters[0].page, 0);
}

#[test]
fn ambiguous_native_records_are_refused_instead_of_choosing_an_offset() {
    let (mut native, _, regions) = resource(true);
    let second = native.clone();
    native.extend([0xd3; 9]);
    native.extend(second);
    let (zen, bytes) = package(&native, &regions);
    assert!(
        CookedNanite::read(&zen, &bytes, 0)
            .unwrap_err()
            .to_string()
            .contains("ambiguous")
    );
}

#[test]
fn incomplete_records_invalid_statistics_and_bad_streams_are_refused() {
    let (native, bulk, regions) = resource(true);
    for end in [0, 13, 814, 900, native.len() - 1] {
        assert!(CookedNanite::at(&native[..end], 0, &regions).is_err());
    }
    let mut bad = native.clone();
    let end = bad.len();
    put(&mut bad, end - 4, 3);
    let resource = CookedNanite::at(&bad, 0, &regions).unwrap();
    assert!(resource.decode(&bulk).unwrap_err().contains("3"));
    let resource = CookedNanite::at(&native, 0, &regions).unwrap();
    assert!(
        resource
            .decode(&bulk[..100])
            .unwrap_err()
            .contains("exceeds")
    );
    let mut optional = regions;
    optional[0].flags |= 0x200;
    assert!(
        CookedNanite::at(&native, 0, &optional)
            .unwrap_err()
            .contains("unsupported")
    );
}

#[test]
fn full_leaf_flag_and_source_edge_criterion_must_agree() {
    let (native, mut bulk, regions) = resource(true);
    let resource = CookedNanite::at(&native, 0, &regions).unwrap();
    let edge = 5 + 84 + 3 * 16 + 14;
    bulk[edge..edge + 2].copy_from_slice(&0x3c00u16.to_le_bytes());
    assert!(resource.decode(&bulk).unwrap_err().contains("disagree"));
}

#[test]
fn installed_assault_rifle_resource_decodes_all_pages_and_original_full_detail() {
    let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
        return;
    };
    let mut container =
        crate::Container::open(&std::path::Path::new(&paks).join("pakchunk0-Windows.utoc"))
            .unwrap();
    let prefix = "Meteorite/Content/Weapons/rifle/AssaultRifle/default/Mesh/SM_AssaultRifle_GunBody_M_Default";
    let asset = container.read_package(&format!("{prefix}.uasset")).unwrap();
    let bulk = container.read_package(&format!("{prefix}.ubulk")).unwrap();
    let zen = ZenPackage::read(&asset).unwrap();
    let resources = (0..zen.exports.len())
        .filter_map(|index| CookedNanite::read(&zen, &asset, index).ok())
        .collect::<Vec<_>>();
    assert_eq!(resources.len(), 1);
    let source = &resources[0];
    assert_eq!(
        (
            source.root_pages,
            source.pages.len(),
            source.hierarchy_node_count,
            source.cluster_count
        ),
        (1, 57, 73, 3232)
    );
    assert_eq!(
        (
            source.input_triangles,
            source.input_vertices,
            source.input_uv_channels
        ),
        (194138, 217423, 3)
    );
    let mesh = source.decode(&bulk).unwrap();
    assert!(mesh.triangles <= u64::from(source.input_triangles));
    assert!(mesh.triangles > u64::from(source.input_triangles) * 9 / 10);
    assert!(mesh.clusters.iter().all(|c| c.geometry.flags & 4 != 0));
    assert!(
        mesh.clusters
            .iter()
            .flat_map(|c| &c.geometry.vertices)
            .all(|v| v.uvs.len() == 3 && v.position.iter().chain(&v.normal).all(|f| f.is_finite()))
    );
    eprintln!(
        "source AR: {} pages, {} total clusters, {} full leaves, {} full-detail triangles",
        source.pages.len(),
        source.cluster_count,
        mesh.clusters.len(),
        mesh.triangles
    );
}

#[test]
fn empty_bulk_table_rows_are_metadata_not_external_files() {
    let (mut native, _, _) = resource(false);
    // A real root-only cook can retain a valid bulk-table index with zero data.
    put(&mut native, 6, 0);
    let region = StreamRegion {
        offset: 65_000,
        size: 0,
        flags: 0,
        cooked_index: 0,
    };
    let (zen, bytes) = package(&native, std::slice::from_ref(&region));
    let parsed = CookedNanite::read(&zen, &bytes, 0).unwrap();
    assert_eq!(parsed.stream, Some(region));
    assert!(!parsed.requires_external_bulk());
    assert_eq!(parsed.resource_pages(&[]).unwrap().len(), 1);
    assert_eq!(parsed.decode(&[]).unwrap().triangles, 1);
    let (native, _, mut regions) = resource(true);
    regions[0].size = 0;
    assert!(
        CookedNanite::at(&native, 0, &regions)
            .unwrap_err()
            .contains("source region")
    );
}

#[test]
fn installed_declared_assault_rifle_ui_component_decodes_inline_without_bulk() {
    let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
        return;
    };
    let mut container =
        crate::Container::open(&std::path::Path::new(&paks).join("pakchunk0-Windows.utoc"))
            .unwrap();
    let asset = container.read_package("Meteorite/Content/Weapons/rifle/AssaultRifle/default/Mesh/SM_AssaultRifle_UI_GunBody_M_Default.uasset").unwrap();
    let zen = ZenPackage::read(&asset).unwrap();
    let resources = (0..zen.exports.len())
        .filter_map(|index| CookedNanite::read(&zen, &asset, index).ok())
        .collect::<Vec<_>>();
    assert_eq!(resources.len(), 1);
    let resource = &resources[0];
    assert!(!resource.requires_external_bulk());
    assert_eq!(
        (
            resource.root_pages,
            resource.pages.len(),
            resource.cluster_count
        ),
        (1, 1, 1)
    );
    assert_eq!(
        (
            resource.input_triangles,
            resource.input_vertices,
            resource.input_uv_channels
        ),
        (102, 87, 2)
    );
    let stream = resource.stream.as_ref().unwrap();
    assert_eq!(
        (
            stream.offset,
            stream.size,
            stream.flags,
            stream.cooked_index
        ),
        (0, 0, 0x10501, 0)
    );
    let mesh = resource.decode(&[]).unwrap();
    assert_eq!(mesh.triangles, 102);
    assert_eq!(mesh.clusters.len(), 1);
    assert!(
        mesh.clusters[0]
            .geometry
            .vertices
            .iter()
            .all(|v| v.uvs.len() == 2)
    );
}
