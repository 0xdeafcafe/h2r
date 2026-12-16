//! Invented unversioned schemas and object graphs; no retail bytes needed.
use super::*;

fn u32s(bytes: &mut Vec<u8>, values: &[u32]) {
    for value in values {
        bytes.extend(value.to_le_bytes());
    }
}
fn fixture(payload: &[u8]) -> (ZenPackage, Vec<u8>) {
    let mut bytes = crate::testing::build_package("Invented", "default", payload);
    bytes[0x10..0x14].copy_from_slice(&0x2000u32.to_le_bytes());
    let names = u32::from_le_bytes(bytes[0x30..0x34].try_into().unwrap()) as usize;
    bytes[names..names + 4].fill(0); // No imported-package name batch.
    (ZenPackage::read(&bytes).unwrap(), bytes)
}
fn schema(fields: &[(u32, &str, PropertyType)]) -> Schemas {
    BTreeMap::from([(
        "BindingClass".into(),
        Schema {
            name: "BindingClass".into(),
            fields: fields
                .iter()
                .map(|(index, name, kind)| {
                    (
                        *index,
                        Property {
                            name: (*name).into(),
                            kind: kind.clone(),
                        },
                    )
                })
                .collect(),
        },
    )])
}
fn graph() -> Vec<u8> {
    // Same fragment topology as a custom source component, invented values.
    let mut payload = vec![2, 2, 2, 2, 1, 3]; // indices 2,5,7.
    u32s(&mut payload, &[1, 0, 1]); // Name default; local mesh export1.
    u32s(&mut payload, &[0, 1, 1, 0, 1]); // Map removal count0, one named local object.
    u32s(&mut payload, &[0]); // No UObject GUID.
    payload
}

#[test]
fn unversioned_headers_preserve_field_indices_and_zero_masks() {
    let header = UnversionedHeader::read(&[2, 2, 2, 2, 1, 3]).unwrap();
    assert_eq!(header.values_offset, 6);
    assert_eq!(
        header
            .fields
            .iter()
            .map(|field| field.index)
            .collect::<Vec<_>>(),
        [2, 5, 7]
    );
    let header = UnversionedHeader::read(&[0x82, 0x05, 0x01]).unwrap();
    assert_eq!(header.values_offset, 3);
    assert_eq!(
        header.fields,
        [
            SerializedField {
                index: 2,
                zero: true
            },
            SerializedField {
                index: 3,
                zero: false
            }
        ]
    );
    assert!(UnversionedHeader::read(&[0x82, 0x05]).is_err());
    assert!(UnversionedHeader::read(&[0, 0]).is_err());
}

#[test]
fn decodes_named_properties_and_exact_local_object_bindings() {
    let payload = graph();
    let (zen, bytes) = fixture(&payload);
    let schemas = schema(&[
        (2, "VariantName", PropertyType::Name),
        (5, "Mesh", PropertyType::Object),
        (
            7,
            "Permutations",
            PropertyType::Map(Box::new(PropertyType::Name), Box::new(PropertyType::Object)),
        ),
    ]);
    let decoded = decode(&zen, &bytes, 0, "BindingClass", &schemas).unwrap();
    assert_eq!(decoded.native_offset, payload.len());
    assert_eq!(decoded.fields["VariantName"], Value::Text("default".into()));
    let selected = named_map_entry(&decoded.fields["Permutations"], "DEFAULT").unwrap();
    assert_eq!(
        selected,
        &Value::Object(Some(ObjectTarget::Export {
            index: 0,
            name: "default".into()
        }))
    );
    let refs = references(&decoded.fields);
    assert_eq!(
        refs.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(),
        ["Mesh", "Permutations[0].value"]
    );
}

#[test]
fn absent_schemas_and_unknown_fields_refuse_with_exact_requirements() {
    let (zen, bytes) = fixture(&graph());
    let why = decode(&zen, &bytes, 0, "BindingClass", &Schemas::new()).unwrap_err();
    assert!(why.contains("missing cooked schema BindingClass"));
    assert!(why.contains("[2, 5, 7]"));
    let schemas = schema(&[(2, "VariantName", PropertyType::Name)]);
    let why = decode(&zen, &bytes, 0, "BindingClass", &schemas).unwrap_err();
    assert!(why.contains("BindingClass#5"));
    assert!(why.contains("refusing to guess"));
    let mut tagged = bytes.clone();
    tagged[0x10..0x14].fill(0);
    assert!(
        decode(&zen, &tagged, 0, "BindingClass", &schemas)
            .unwrap_err()
            .contains("tagged properties")
    );
}

#[test]
fn zero_masked_values_do_not_consume_a_following_object_reference() {
    let mut payload = vec![0x82, 0x05, 0x01];
    u32s(&mut payload, &[1, 0]); // Object1 then no UObject GUID.
    let (zen, bytes) = fixture(&payload);
    let schemas = schema(&[
        (2, "Disabled", PropertyType::Bool),
        (3, "Mesh", PropertyType::Object),
    ]);
    let decoded = decode(&zen, &bytes, 0, "BindingClass", &schemas).unwrap();
    assert_eq!(decoded.fields["Disabled"], Value::Bool(false));
    assert_eq!(references(&decoded.fields).len(), 1);
    for end in 0..payload.len() {
        let (zen, bytes) = fixture(&payload[..end]);
        assert!(
            decode(&zen, &bytes, 0, "BindingClass", &schemas).is_err(),
            "prefix {end}"
        );
    }
}

#[test]
fn negative_package_indices_resolve_the_declared_package_and_export_hash() {
    let (mut zen, _) = fixture(&[0, 1, 0, 0, 0, 0]);
    zen.imports = vec![crate::ObjectIndex {
        raw: 0x8000_0001_0000_0000,
    }];
    zen.export_hashes = vec![0x1234_5678];
    let imports = vec!["/Game/Other".into(), "/Game/DeclaredMaterial".into()];
    assert_eq!(
        resolve_object(&zen, &imports, -1).unwrap(),
        Some(ObjectTarget::Package {
            package: "/Game/DeclaredMaterial".into(),
            public_export_hash: 0x1234_5678
        })
    );
    assert_eq!(resolve_object(&zen, &imports, 0).unwrap(), None);
    assert!(resolve_object(&zen, &imports, -2).is_err());
    assert!(resolve_object(&zen, &imports, i32::MIN).is_err());
    zen.imports[0].raw = 0x4000_0000_0000_1234;
    assert_eq!(
        resolve_object(&zen, &imports, -1).unwrap(),
        Some(ObjectTarget::Script {
            raw: 0x4000_0000_0000_1234
        })
    );
}

fn texture_parameter(name: &str, association: u64, index: i64) -> Value {
    Value::Fields(BTreeMap::from([
        (
            "ParameterInfo".into(),
            Value::Fields(BTreeMap::from([
                ("Name".into(), Value::Text(name.into())),
                ("Association".into(), Value::Unsigned(association)),
                ("Index".into(), Value::Signed(index)),
            ])),
        ),
        (
            "ParameterValue".into(),
            Value::Object(Some(ObjectTarget::Package {
                package: "/Game/ActualTexture".into(),
                public_export_hash: 99,
            })),
        ),
    ]))
}
#[test]
fn material_bindings_keep_parameter_namespaces_and_reject_duplicate_identities() {
    let fields = BTreeMap::from([(
        "TextureParameterValues".into(),
        Value::Array(vec![
            texture_parameter("Diffuse", 2, -1),
            texture_parameter("Diffuse", 0, 0),
        ]),
    )]);
    let textures = material_textures(&fields).unwrap();
    assert_eq!(textures.len(), 2);
    assert_eq!(textures[0].parameter.name, "Diffuse");
    assert_eq!(textures[0].parameter.association, 2);
    let duplicate = BTreeMap::from([(
        "TextureParameterValues".into(),
        Value::Array(vec![
            texture_parameter("Diffuse", 2, -1),
            texture_parameter("DIFFUSE", 2, -1),
        ]),
    )]);
    assert!(
        material_textures(&duplicate)
            .unwrap_err()
            .contains("duplicate")
    );
}

#[test]
fn variant_selection_requires_a_unique_declared_name_and_does_not_use_ordinals() {
    let map = Value::Map(vec![
        (Value::Text("special".into()), Value::Signed(1)),
        (Value::Text("default".into()), Value::Signed(2)),
    ]);
    assert_eq!(named_map_entry(&map, "default").unwrap(), &Value::Signed(2));
    assert!(named_map_entry(&map, "nonexistent").is_err());
    let map = Value::Map(vec![
        (Value::Text("default".into()), Value::Signed(1)),
        (Value::Text("DEFAULT".into()), Value::Signed(2)),
    ]);
    assert!(
        named_map_entry(&map, "default")
            .unwrap_err()
            .contains("ambiguous")
    );
}

#[test]
fn source_udim_to_atlas_mapping_requires_explicit_uv_semantics() {
    assert_eq!(
        atlas_uv([5.5, 0.25], [6, 1], UvSpace::Udim).unwrap(),
        [5.5 / 6.0, 0.25]
    );
    assert_eq!(
        atlas_uv([0.75, 0.25], [6, 1], UvSpace::Atlas).unwrap(),
        [0.75, 0.25]
    );
    assert_eq!(
        atlas_uv([-1.0, 2.0], [1, 1], UvSpace::Udim).unwrap(),
        [-1.0, 2.0]
    );
    assert!(atlas_uv([0.0, 0.0], [0, 1], UvSpace::Udim).is_err());
    assert!(atlas_uv([f32::NAN, 0.0], [6, 1], UvSpace::Udim).is_err());
}

#[test]
fn recovered_types_preserve_unknown_slots_and_unresolved_parent_gaps() {
    fn property(name: &str, kind: u8, dim: u16) -> crate::reflection::Property {
        crate::reflection::Property {
            name: name.into(),
            kind,
            array_dim: dim,
            offset: 0,
            flags: 0,
            type_name: None,
            type_constructor: 0,
            children: Vec::new(),
        }
    }
    let reflection = crate::reflection::Reflection {
        registrations: 1,
        records: BTreeMap::from([(
            "BindingClass".into(),
            crate::reflection::Record {
                name: "BindingClass".into(),
                kind: "class",
                parent: None,
                parent_constructor: 0x1234,
                properties: vec![
                    property("Unsupported", 0x1d, 1),
                    property("Mesh", 0x12, 1),
                    property("Weights", 0x0a, 2),
                ],
            },
        )]),
    };
    let result = from_reflection(&reflection, &BTreeMap::new()).unwrap();
    let fields = &result.schemas["BindingClass"].fields;
    assert!(!fields.contains_key(&0));
    assert_eq!(fields[&1].name, "Mesh");
    assert_eq!(fields[&2].name, "Weights[0]");
    assert_eq!(fields[&3].name, "Weights[1]");
    assert!(result.gaps.iter().any(|g| g.index == Some(0)));
    assert!(
        result
            .gaps
            .iter()
            .any(|g| g.index.is_none() && g.reason.contains("0x1234"))
    );
}

#[test]
fn source_soft_object_paths_preserve_explicit_package_asset_and_subobject() {
    let (mut zen, _) = fixture(&[0, 1, 0, 0, 0, 0]);
    zen.names = vec!["/Game/Explicit/Mesh".into(), "MeshAsset".into()];
    let mut bytes = Vec::new();
    u32s(&mut bytes, &[0, 0, 1, 0, 5]);
    bytes.extend(b"Part\0");
    let mut reader = Reader::new(&bytes);
    let mut budget = 32;
    let value = read_value(
        &mut reader,
        &zen,
        &[],
        &Schemas::new(),
        &PropertyType::SoftObject,
        false,
        0,
        &mut budget,
    )
    .unwrap();
    assert_eq!(
        value,
        Value::Object(Some(ObjectTarget::Soft {
            package: "/Game/Explicit/Mesh".into(),
            asset: "MeshAsset".into(),
            sub_path: "Part".into()
        }))
    );
    assert_eq!(reader.pos, bytes.len());
}

/// Opt-in actual-source proof using schemas recovered from the same owner's
/// executable. No asset paths, skin identifiers or native offsets are fixed.
#[test]
fn owner_binding_export_decodes_against_recovered_class_metadata() {
    let Some(asset) = std::env::var_os("CAMPAIGN_EVOLVED_BINDING_ASSET") else {
        return;
    };
    let exe = std::env::var_os("CAMPAIGN_EVOLVED_EXE")
        .expect("source binding proof needs CAMPAIGN_EVOLVED_EXE");
    let class = std::env::var("CAMPAIGN_EVOLVED_BINDING_CLASS")
        .expect("source binding proof needs the verified class name");
    let bytes = std::fs::read(asset).unwrap();
    let zen = ZenPackage::read(&bytes).unwrap();
    let reflection = crate::reflection::recover(std::path::Path::new(&exe)).unwrap();
    let recovered = from_reflection(&reflection, &ue5_native_types()).unwrap();
    let wrapper_class = recovered.schemas[&class]
        .fields
        .values()
        .any(|field| field.name == "CookedAssetsReferencedByTag");
    let decoded = if wrapper_class {
        let wrapper = tag_wrapper(&zen, &bytes, 0, &class, &recovered.schemas).unwrap();
        eprintln!(
            "wrapper AssetReference={:?}, ModelRegionStringTable={:?}, {} cooked references",
            wrapper.asset_reference,
            wrapper.model_region_string_table,
            wrapper.cooked_assets.len()
        );
        if wrapper.decoded.fields.contains_key("RuntimeVariants") {
            eprintln!(
                "declared model variants: {:#?}",
                wrapper_model_variants(&wrapper).unwrap()
            );
        }
        wrapper.decoded
    } else {
        decode(&zen, &bytes, 0, &class, &recovered.schemas).unwrap()
    };
    eprintln!(
        "{class}: {} source fields, {} exact object bindings, native boundary {}",
        decoded.fields.len(),
        references(&decoded.fields).len(),
        decoded.native_offset
    );
    eprintln!("{:#?}", decoded.fields);
}

#[test]
fn runtime_components_follow_named_permutations_and_keep_static_attachments() {
    let target = |asset: &str| ObjectTarget::Soft {
        package: format!("/Game/Explicit/{asset}"),
        asset: asset.into(),
        sub_path: String::new(),
    };
    let component = |asset: &str| {
        Value::Fields(BTreeMap::from([
            ("Asset".into(), Value::Object(Some(target(asset)))),
            ("Transform".into(), Value::Bytes(vec![99; 80])),
            (
                "MaterialOverrides".into(),
                Value::Array(vec![Value::Fields(BTreeMap::from([
                    (
                        "MaterialSlotName".into(),
                        Value::Text("DeclaredBodySlot".into()),
                    ),
                    (
                        "OverrideMaterial".into(),
                        Value::Object(Some(target("DeclaredMaterial"))),
                    ),
                ]))]),
            ),
        ]))
    };
    let selected = Value::Fields(BTreeMap::from([
        (
            "SkeletalMeshes".into(),
            Value::Array(vec![component("SelectedGun")]),
        ),
        (
            "StaticMeshes".into(),
            Value::Array(vec![
                component("SelectedTrigger"),
                component("SelectedBullet"),
            ]),
        ),
    ]));
    let fields = BTreeMap::from([(
        "RuntimeRegions".into(),
        Value::Map(vec![(
            Value::Text("body".into()),
            Value::Fields(BTreeMap::from([(
                "Permutations".into(),
                Value::Map(vec![
                    (Value::Text("another".into()), Value::Zero),
                    (Value::Text("declared".into()), selected),
                ]),
            )])),
        )]),
    )]);
    let result = runtime_components(&fields, "body", "declared").unwrap();
    assert_eq!(result.components.len(), 3);
    assert_eq!(result.components[0].kind, ComponentKind::Skeletal);
    assert_eq!(result.components[1].kind, ComponentKind::Static);
    assert_eq!(result.components[0].asset, target("SelectedGun"));
    assert_eq!(result.components[0].materials[0].slot, "DeclaredBodySlot");
    assert_eq!(
        result.components[0].materials[0].material,
        Some(target("DeclaredMaterial"))
    );
    assert_eq!(
        result.components[1].fields["Transform"],
        Value::Bytes(vec![99; 80])
    );
    assert!(result.omitted_arrays.is_empty());
    assert!(runtime_components(&fields, "body", "default").is_err());
}

#[test]
fn omitted_component_arrays_remain_an_explicit_unresolved_default() {
    let fields = BTreeMap::from([(
        "RuntimeRegions".into(),
        Value::Map(vec![(
            Value::Text("region".into()),
            Value::Fields(BTreeMap::from([(
                "Permutations".into(),
                Value::Map(vec![(
                    Value::Text("permutation".into()),
                    Value::Fields(BTreeMap::new()),
                )]),
            )])),
        )]),
    )]);
    let selection = runtime_components(&fields, "region", "permutation").unwrap();
    assert!(selection.components.is_empty());
    assert_eq!(selection.omitted_arrays, ["SkeletalMeshes", "StaticMeshes"]);
}

#[test]
fn native_lwc_transform_reads_ten_doubles_and_preserves_a_negative_scale() {
    let mut bytes = Vec::new();
    for value in [0.0f64, 0.0, 0.0, 1.0, 12.0, -4.0, 5.0, -1.0, 2.0, 3.0] {
        bytes.extend(value.to_le_bytes());
    }
    let (zen, _) = fixture(&[]);
    let mut reader = Reader::new(&bytes);
    let mut budget = 32;
    let value = read_value(
        &mut reader,
        &zen,
        &[],
        &Schemas::new(),
        &PropertyType::Transform { double: true },
        false,
        0,
        &mut budget,
    )
    .unwrap();
    let Value::Fields(fields) = value else {
        panic!("expected transform")
    };
    assert_eq!(reader.pos, 80);
    assert_eq!(
        fields["Translation"],
        Value::Array(vec![
            Value::Number(12.0),
            Value::Number(-4.0),
            Value::Number(5.0)
        ])
    );
    assert_eq!(
        fields["Scale3D"],
        Value::Array(vec![
            Value::Number(-1.0),
            Value::Number(2.0),
            Value::Number(3.0)
        ])
    );
}

#[test]
fn tag_wrapper_uses_reflected_actor_reference_instead_of_import_order() {
    let mut payload = vec![0; 4];
    payload.extend([0, 2, 1, 3]); // Fields0 AssetReference,2 CookedAssetsReferencedByTag.
    u32s(&mut payload, &[1, 1, 1, 0]); // Exact local actor; one local tag; UObjectGUID0.
    let (zen, bytes) = fixture(&payload);
    let schemas = schema(&[
        (0, "AssetReference", PropertyType::Object),
        (1, "DefaultAssetReference", PropertyType::Object),
        (
            2,
            "CookedAssetsReferencedByTag",
            PropertyType::Array(Box::new(PropertyType::Object)),
        ),
        (3, "BinaryBlobSize", PropertyType::U32),
    ]);
    let wrapper = tag_wrapper(&zen, &bytes, 0, "BindingClass", &schemas).unwrap();
    assert_eq!(
        wrapper.asset_reference,
        Some(ObjectTarget::Export {
            index: 0,
            name: "default".into()
        })
    );
    assert!(wrapper.default_asset_reference.is_none());
    assert_eq!(wrapper.cooked_assets.len(), 1);
    assert_eq!(wrapper.decoded.native_offset, payload.len());
    let bad_schemas = schema(&[(0, "AssetReference", PropertyType::Object)]);
    assert!(
        tag_wrapper(&zen, &bytes, 0, "BindingClass", &bad_schemas)
            .unwrap_err()
            .contains("wrapper contract")
    );
}

#[test]
fn blueprint_export_identity_and_component_outer_are_exact() {
    let (mut zen, mut bytes) = fixture(&[0, 1, 0, 0, 0, 0]);
    let offset = u32::from_le_bytes(bytes[0x20..0x24].try_into().unwrap()) as usize;
    bytes[offset + 56..offset + 64].copy_from_slice(&0x1234u64.to_le_bytes());
    let target = ObjectTarget::Package {
        package: zen.name.clone(),
        public_export_hash: 0x1234,
    };
    assert_eq!(package_export(&zen, &bytes, &target).unwrap(), 0);
    let class = zen.exports[0].class.raw;
    let mut component = zen.exports[0].clone();
    component.name = "ArbitraryComponentName".into();
    component.outer.raw = 0;
    zen.exports.push(component.clone());
    component.outer.raw = u64::MAX;
    zen.exports.push(component);
    assert_eq!(owned_components(&zen, 0, class).unwrap(), [1]);
    let wrong = ObjectTarget::Package {
        package: zen.name.clone(),
        public_export_hash: 0x5678,
    };
    // Use the original single-row map for public export matching.
    zen.exports.truncate(1);
    assert!(package_export(&zen, &bytes, &wrong).is_err());
}

#[test]
fn model_wrapper_variant_selection_uses_named_region_permutation_pairs() {
    let fields = BTreeMap::from([(
        "RuntimeVariants".into(),
        Value::Array(vec![Value::Fields(BTreeMap::from([
            ("VariantName".into(), Value::Text("declared_variant".into())),
            (
                "Permutations".into(),
                Value::Map(vec![(
                    Value::Text("gun_region".into()),
                    Value::Text("source_permutation".into()),
                )]),
            ),
        ]))]),
    )]);
    let wrapper = TagWrapper {
        asset_reference: None,
        default_asset_reference: None,
        cooked_assets: Vec::new(),
        model_region_string_table: None,
        object_tag: None,
        decoded: Decoded {
            fields,
            native_offset: 0,
        },
    };
    let variant = wrapper_model_variant(&wrapper, "declared_variant").unwrap();
    assert_eq!(variant.permutations["gun_region"], "source_permutation");
    assert!(wrapper_model_variant(&wrapper, "default").is_err());
}

#[test]
fn reflected_transform_zero_mask_preserves_native_quat_and_vector_boundaries() {
    // Transform is a reflected struct. Its member header selects Rotation,
    // zero Translation, and Scale3D, so it occupies 59 bytes, not native80.
    let mut payload = vec![0, 3, 0x80, 7, 2];
    for value in [0.0f64, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0] {
        payload.extend(value.to_le_bytes());
    }
    u32s(&mut payload, &[0]);
    let mut schemas = schema(&[(0, "Transform", PropertyType::Struct("Transform".into()))]);
    schemas.insert(
        "Transform".into(),
        Schema {
            name: "Transform".into(),
            fields: BTreeMap::from([
                (
                    0,
                    Property {
                        name: "Rotation".into(),
                        kind: PropertyType::Quaternion { double: true },
                    },
                ),
                (
                    1,
                    Property {
                        name: "Translation".into(),
                        kind: PropertyType::Vector {
                            double: true,
                            components: 3,
                        },
                    },
                ),
                (
                    2,
                    Property {
                        name: "Scale3D".into(),
                        kind: PropertyType::Vector {
                            double: true,
                            components: 3,
                        },
                    },
                ),
            ]),
        },
    );
    let (zen, bytes) = fixture(&payload);
    let decoded = decode(&zen, &bytes, 0, "BindingClass", &schemas).unwrap();
    assert_eq!(decoded.native_offset, 65);
    let Value::Fields(transform) = &decoded.fields["Transform"] else {
        panic!("expected reflected transform")
    };
    assert_eq!(
        transform["Rotation"],
        Value::Array(vec![
            Value::Number(0.0),
            Value::Number(0.0),
            Value::Number(0.0),
            Value::Number(1.0)
        ])
    );
    assert_eq!(
        transform["Translation"],
        Value::Array(vec![Value::Number(0.0); 3])
    );
    assert_eq!(
        transform["Scale3D"],
        Value::Array(vec![Value::Number(1.0); 3])
    );
    payload[5 + 24..5 + 32].fill(0); // Invalid all-zero source quaternion.
    let (zen, bytes) = fixture(&payload);
    assert!(
        decode(&zen, &bytes, 0, "BindingClass", &schemas)
            .unwrap_err()
            .contains("not normalized")
    );
    assert!(!ue5_native_types().contains_key("Transform"));
}

/// Opt-in material evidence over exact source roots, with one byte read per
/// unique cooked chunk. Report output is an owner-chosen persistent artifact.
#[test]
fn owner_material_parameter_report() {
    use serde_json::{Value as Json, json};
    use std::{path::PathBuf, sync::Arc};
    type Package = (Arc<Vec<u8>>, Arc<ZenPackage>);
    #[derive(Default)]
    struct Cache {
        chunks: BTreeMap<u32, Package>,
        names: BTreeMap<String, Package>,
        files: BTreeMap<String, String>,
        bulk: BTreeMap<u32, Arc<Vec<u8>>>,
        bytes: u64,
    }
    fn load(
        container: &mut crate::Container,
        cache: &mut Cache,
        path: &str,
    ) -> Result<Package, String> {
        let identity = path.to_ascii_lowercase();
        if let Some(package) = cache.names.get(&identity) {
            return Ok(package.clone());
        }
        // Suffixes only narrow reads. The parsed Zen package name must equal
        // the declared object identity; no mount or material role is guessed.
        let (_, relative) = path
            .strip_prefix('/')
            .and_then(|p| p.split_once('/'))
            .ok_or("material report needs an absolute virtual package identity")?;
        let suffix = format!("/content/{relative}.uasset").to_ascii_lowercase();
        let candidates: Vec<_> = container
            .packages()
            .iter()
            .filter(|p| p.name.to_ascii_lowercase().ends_with(&suffix))
            .cloned()
            .collect();
        if candidates.is_empty() || candidates.len() > 128 {
            return Err(format!("no bounded source package candidates for {path}"));
        }
        let mut selected: Option<Package> = None;
        for candidate in candidates {
            let package = if let Some(package) = cache.chunks.get(&candidate.chunk) {
                package.clone()
            } else {
                cache.bytes = cache
                    .bytes
                    .checked_add(candidate.size)
                    .ok_or("material proof byte count overflow")?;
                if cache.bytes > 512 << 20 {
                    return Err("material proof exceeds source read budget".into());
                }
                let bytes = Arc::new(
                    container
                        .read_chunk(candidate.chunk as usize)
                        .map_err(|why| why.to_string())?,
                );
                let zen = Arc::new(ZenPackage::read(&bytes).map_err(|why| why.to_string())?);
                let package = (bytes, zen);
                cache.chunks.insert(candidate.chunk, package.clone());
                package
            };
            if package.1.name.eq_ignore_ascii_case(path) {
                if let Some((old, _)) = &selected {
                    if old.as_slice() != package.0.as_slice() {
                        return Err(format!(
                            "conflicting material package identities for {path}"
                        ));
                    }
                }
                selected = Some(package);
                cache.files.insert(identity.clone(), candidate.name.clone());
            }
        }
        let package = selected.ok_or_else(|| format!("no source Zen package declares {path}"))?;
        cache.names.insert(identity, package.clone());
        Ok(package)
    }
    let Some(roots) = std::env::var_os("CAMPAIGN_EVOLVED_MATERIAL_ROOTS") else {
        return;
    };
    let paks = PathBuf::from(
        std::env::var_os("CAMPAIGN_EVOLVED_PAKS").expect("material proof needs source Paks"),
    );
    let exe = PathBuf::from(
        std::env::var_os("CAMPAIGN_EVOLVED_EXE").expect("material proof needs matching executable"),
    );
    let reflection = crate::reflection::recover(&exe).unwrap();
    let recovered = from_reflection(&reflection, &ue5_native_types()).unwrap();
    let scripts = crate::script_objects::ScriptObjects::open(&paks.join("global.utoc")).unwrap();
    let mut container = crate::Container::open(&paks.join("pakchunk0-Windows.utoc")).unwrap();
    let mut cache = Cache::default();
    let mut reports = Vec::new();
    let mut root_errors = Vec::new();
    for root in roots.to_string_lossy().split(';').filter(|s| !s.is_empty()) {
        let mut current = root.to_owned();
        let mut target: Option<ObjectTarget> = None;
        let mut chain = Vec::new();
        let mut seen = BTreeSet::new();
        for depth in 0..32 {
            assert!(
                seen.insert(current.to_ascii_lowercase()),
                "source material parent cycle at {current}"
            );
            let (bytes, zen) = load(&mut container, &mut cache, &current).unwrap();
            let export = if let Some(target) = &target {
                package_export(&zen, &bytes, target).unwrap()
            } else {
                let candidates: Vec<_> = zen
                    .exports
                    .iter()
                    .enumerate()
                    .filter(|(_, entry)| {
                        scripts.class_path(entry.class).ok().is_some_and(|class| {
                            class.ends_with(".MaterialInstanceConstant")
                                || class.ends_with(".MaterialInstance")
                                || class.ends_with(".Material")
                        })
                    })
                    .map(|(index, _)| index)
                    .collect();
                assert_eq!(
                    candidates.len(),
                    1,
                    "root must have exactly one typed source material"
                );
                candidates[0]
            };
            let class_path = scripts.class_path(zen.exports[export].class).unwrap();
            let class = class_path.rsplit('.').next().unwrap();
            let decoded = match decode(&zen, &bytes, export, class, &recovered.schemas) {
                Ok(decoded) => decoded,
                Err(why) => {
                    chain.push(json!({"package":current,"class":class_path,"decode_error":why}));
                    if depth == 0 {
                        root_errors.push(format!(
                            "source material root cannot decode: {current}: {why}"
                        ));
                    }
                    break;
                }
            };
            let textures = material_textures(&decoded.fields).unwrap();
            let mut texture_reports = Vec::new();
            for texture in textures {
                let metadata = match &texture.texture {
                    Some(reference @ ObjectTarget::Package { package, .. })
                    | Some(reference @ ObjectTarget::Soft { package, .. }) => {
                        let (texture_bytes, texture_zen) =
                            load(&mut container, &mut cache, package).unwrap();
                        let export =
                            package_export(&texture_zen, &texture_bytes, reference).unwrap();
                        match crate::texture::CookedTexture::read(
                            &texture_zen,
                            &texture_bytes,
                            export,
                        ) {
                            Ok(texture) => {
                                json!({"format":format!("{:?}",texture.format),"size":texture.size,"mips":texture.mip_count,"storage":match &texture.storage { crate::texture::TextureStorage::Virtual(v) => json!({"virtual_blocks":v.blocks,"tile_size":v.tile_size,"border":v.border}), crate::texture::TextureStorage::Linear(_) => json!("linear") }})
                            }
                            Err(why) => json!({"metadata_error":why.to_string()}),
                        }
                    }
                    None => Json::Null,
                    Some(reference) => json!({"non_package_target":reference}),
                };
                texture_reports.push(json!({"identity":texture.parameter,"target":texture.texture,"metadata":metadata}));
            }
            let numeric_parameters = |field: &str| -> Json {
                let Some(Value::Array(entries)) = decoded.fields.get(field) else {
                    return Json::Null;
                };
                Json::Array(
                    entries
                        .iter()
                        .map(|entry| {
                            let Value::Fields(entry) = entry else {
                                return json!({"invalid_entry":entry});
                            };
                            let info = entry.get("ParameterInfo");
                            let value = match entry.get("ParameterValue") {
                                Some(Value::Bytes(bytes))
                                    if field == "VectorParameterValues" && bytes.len() == 16 =>
                                {
                                    json!(
                                        bytes
                                            .chunks_exact(4)
                                            .map(|p| f32::from_le_bytes(p.try_into().unwrap()))
                                            .collect::<Vec<_>>()
                                    )
                                }
                                Some(Value::Bytes(bytes))
                                    if field == "DoubleVectorParameterValues"
                                        && bytes.len() == 32 =>
                                {
                                    json!(
                                        bytes
                                            .chunks_exact(8)
                                            .map(|p| f64::from_le_bytes(p.try_into().unwrap()))
                                            .collect::<Vec<_>>()
                                    )
                                }
                                other => json!(other),
                            };
                            json!({"identity":info,"value":value})
                        })
                        .collect(),
                )
            };
            let numeric = json!({"scalar":numeric_parameters("ScalarParameterValues"),"vector":numeric_parameters("VectorParameterValues"),"double_vector":numeric_parameters("DoubleVectorParameterValues")});
            let relevant: BTreeMap<_, _> = decoded
                .fields
                .iter()
                .filter(|(name, _)| {
                    matches!(
                        name.as_str(),
                        "Parent"
                            | "ScalarParameterValues"
                            | "VectorParameterValues"
                            | "BasePropertyOverrides"
                            | "BlendMode"
                            | "ShadingModel"
                            | "TwoSided"
                            | "OpacityMaskClipValue"
                            | "TextureParameterValues"
                            | "StaticParametersRuntime"
                            | "StaticParameters"
                            | "CachedData"
                    )
                })
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect();
            let payload = zen.export_payload(&bytes, export).unwrap();
            let exports: Vec<_> = zen
                .exports
                .iter()
                .map(
                    |entry| json!({"name":entry.name,"class":scripts.class_path(entry.class).ok()}),
                )
                .collect();
            chain.push(json!({"package":current,"class":class_path,"native_offset":decoded.native_offset,"export_size":zen.exports[export].serial_size,"native_tail_bytes":payload.len()-decoded.native_offset,"native_tail_prefix":&payload[decoded.native_offset..payload.len().min(decoded.native_offset+64)],"exports":exports,"textures":texture_reports,"numeric_parameters":numeric,"source_fields":relevant}));
            if class == "Material" {
                break;
            }
            match decoded.fields.get("Parent") {
                Some(Value::Object(Some(parent @ ObjectTarget::Package { package, .. })))
                | Some(Value::Object(Some(parent @ ObjectTarget::Soft { package, .. }))) => {
                    current = package.clone();
                    target = Some(parent.clone());
                }
                other => {
                    chain.push(json!({"parent_resolution_gap":other}));
                    break;
                }
            }
            assert!(depth < 31, "material inheritance limit reached");
        }
        reports.push(json!({"root":root,"chain":chain}));
    }
    let mut meshes = Vec::new();
    if let Some(paths) = std::env::var_os("CAMPAIGN_EVOLVED_MATERIAL_MESHES") {
        for path in paths.to_string_lossy().split(';').filter(|s| !s.is_empty()) {
            let (bytes, zen) = load(&mut container, &mut cache, path).unwrap();
            let mut candidates = Vec::new();
            for (export, entry) in zen.exports.iter().enumerate() {
                let class = scripts.class_path(entry.class).unwrap();
                if class.ends_with(".StaticMesh") || class.ends_with(".SkeletalMesh") {
                    candidates.push((export, class));
                }
            }
            assert_eq!(
                candidates.len(),
                1,
                "source UV report needs one typed mesh per package"
            );
            let (export, class) = &candidates[0];
            let mut uv_sets: Vec<Vec<Vec<[f32; 2]>>> = Vec::new();
            let layout = if class.ends_with(".StaticMesh") {
                let resource =
                    crate::nanite_resource::CookedNanite::read(&zen, &bytes, *export).unwrap();
                let file = &cache.files[&path.to_ascii_lowercase()];
                let companion = format!("{}.ubulk", file.strip_suffix(".uasset").unwrap());
                let bulk = if let Some(package) = container.package(&companion).cloned() {
                    if let Some(bytes) = cache.bulk.get(&package.chunk) {
                        Arc::clone(bytes)
                    } else {
                        cache.bytes += package.size;
                        assert!(
                            cache.bytes <= 512 << 20,
                            "source UV proof exceeds byte budget"
                        );
                        let bytes = Arc::new(container.read_chunk(package.chunk as usize).unwrap());
                        cache.bulk.insert(package.chunk, Arc::clone(&bytes));
                        bytes
                    }
                } else {
                    Arc::new(Vec::new())
                };
                let mesh = resource.decode(&bulk).unwrap();
                let mut channels = vec![Vec::new(); usize::from(mesh.input_uv_channels)];
                for cluster in &mesh.clusters {
                    for vertex in &cluster.geometry.vertices {
                        for (out, uv) in channels.iter_mut().zip(&vertex.uvs) {
                            out.push(*uv);
                        }
                    }
                }
                uv_sets.push(channels);
                "full_detail_nanite"
            } else {
                let frames = crate::skeletal_mesh::discover_streams(
                    &bytes,
                    crate::skeletal_mesh::Limits::default(),
                )
                .unwrap();
                assert!(!frames.is_empty());
                for frame in frames {
                    uv_sets.push(frame.streams.uvs);
                }
                "all_fully_validated_skeletal_frames"
            };
            let frames: Vec<_> = uv_sets.iter().enumerate().map(|(frame, channels)| {
                let ranges: Vec<_> = channels.iter().enumerate().map(|(channel, values)| {
                    assert!(!values.is_empty());
                    let mut min = [f32::INFINITY; 2];
                    let mut max = [f32::NEG_INFINITY; 2];
                    let mut tiles = BTreeSet::new();
                    for uv in values {
                        assert!(uv.iter().all(|n| n.is_finite()));
                        for axis in 0..2 { min[axis] = min[axis].min(uv[axis]); max[axis] = max[axis].max(uv[axis]); }
                        tiles.insert((uv[0].floor() as i32, uv[1].floor() as i32));
                    }
                    json!({"channel":channel,"vertices":values.len(),"min":min,"max":max,"integer_tile_cells":tiles.into_iter().collect::<Vec<_>>()})
                }).collect();
                json!({"frame":frame,"uv_ranges":ranges})
            }).collect();
            meshes.push(json!({"package":path,"class":class,"layout":layout,"frames":frames}));
        }
    }
    let report = json!({"materials":reports,"meshes":meshes,"unique_chunks_read":cache.chunks.len()+cache.bulk.len(),"source_bytes_read":cache.bytes,"semantics_gap":"Parameter names and source UV/block metadata do not prove root shader uniform-expression interpretation; no filename roles or implicit UV remapping applied."});
    if let Some(path) = std::env::var_os("CAMPAIGN_EVOLVED_MATERIAL_REPORT") {
        std::fs::write(path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    }
    eprintln!("{}", serde_json::to_string_pretty(&report).unwrap());
    assert!(root_errors.is_empty(), "{}", root_errors.join("\n"));
}
