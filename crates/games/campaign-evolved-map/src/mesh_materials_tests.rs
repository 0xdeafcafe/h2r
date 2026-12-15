use super::*;

fn zen() -> ZenPackage {
    let mut zen = ZenPackage::read(&crate::testing::build_package("P", "Mesh", b"bytes")).unwrap();
    zen.names = vec!["Source_Slot".into(), "Import_Slot".into()];
    zen
}
fn uv(b: &mut Vec<u8>) {
    b.extend(1u32.to_le_bytes());
    b.extend(0u32.to_le_bytes());
    for value in [4f32, 2., 0., 0.] {
        b.extend(value.to_le_bytes());
    }
}
fn static_table(imported: bool) -> Vec<u8> {
    let mut b = 1u32.to_le_bytes().to_vec();
    b.extend((-1i32).to_le_bytes());
    b.extend(0u32.to_le_bytes());
    b.extend(0u32.to_le_bytes());
    if imported {
        b.extend(1u32.to_le_bytes());
        b.extend(0u32.to_le_bytes());
    }
    uv(&mut b);
    b
}
fn skeletal_table(imported: bool) -> Vec<u8> {
    let mut b = 1u32.to_le_bytes().to_vec();
    b.extend((-1i32).to_le_bytes());
    b.extend(0u32.to_le_bytes());
    b.extend(0u32.to_le_bytes());
    b.extend(u32::from(imported).to_le_bytes());
    if imported {
        b.extend(1u32.to_le_bytes());
        b.extend(0u32.to_le_bytes());
    }
    uv(&mut b);
    b
}

#[test]
fn static_slots_preserve_source_identity_reference_and_uv_metadata() {
    let zen = zen();
    for (layout, imported) in [
        (StaticLayout::Cooked, false),
        (StaticLayout::ImportedName, true),
    ] {
        let b = static_table(imported);
        let result = read_static_table(&zen, &["/Game/Material".into()], &b, layout, 1).unwrap();
        assert_eq!(result.consumed, b.len());
        assert_eq!(result.slots[0].name, "Source_Slot");
        assert_eq!(
            result.slots[0].imported_name.as_deref(),
            imported.then_some("Import_Slot")
        );
        assert!(
            matches!(&result.slots[0].material,Some(ObjectTarget::Package {package,..}) if package=="/Game/Material")
        );
        assert_eq!(
            result.slots[0].uv.as_ref().unwrap().channels,
            [4., 2., 0., 0.]
        );
        for end in 0..b.len() {
            assert!(
                read_static_table(&zen, &["/Game/Material".into()], &b[..end], layout, 1).is_err()
            );
        }
    }
}

#[test]
fn skeletal_slots_parse_conditional_import_name_and_explicit_null() {
    let zen = zen();
    for imported in [false, true] {
        let mut b = skeletal_table(imported);
        b[4..8].copy_from_slice(&0u32.to_le_bytes());
        let result = read_skeletal_table(&zen, &[], &b, false, 1).unwrap();
        assert_eq!(result.consumed, b.len());
        assert!(result.slots[0].material.is_none());
        assert_eq!(
            result.slots[0].imported_name.as_deref(),
            imported.then_some("Import_Slot")
        );
        for end in 0..b.len() {
            assert!(read_skeletal_table(&zen, &[], &b[..end], false, 1).is_err());
        }
    }
}

#[test]
fn malformed_counts_names_references_flags_and_densities_refuse() {
    let zen = zen();
    let imports = vec!["/Game/Material".into()];
    let b = static_table(false);
    for (at, value) in [
        (0, 257u32),
        (4, (-2i32) as u32),
        (8, 100u32),
        (16, 2u32),
        (24, f32::NAN.to_bits()),
    ] {
        let mut bad = b.clone();
        bad[at..at + 4].copy_from_slice(&value.to_le_bytes());
        assert!(
            read_static_table(&zen, &imports, &bad, StaticLayout::Cooked, 1).is_err(),
            "offset {at}"
        );
    }
    assert!(read_static_table(&zen, &imports, &b, StaticLayout::Cooked, 2).is_err());
}

#[test]
fn schema_property_slots_keep_order_and_require_explicit_fields() {
    let fields = BTreeMap::from([(
        "StaticMaterials".into(),
        Value::Array(vec![Value::Fields(BTreeMap::from([
            ("MaterialSlotName".into(), Value::Text("Exact_Slot".into())),
            ("MaterialInterface".into(), Value::Object(None)),
        ]))]),
    )]);
    let result = from_properties(&fields, "StaticMaterials", 1).unwrap();
    assert_eq!(result.slots[0].name, "Exact_Slot");
    assert!(result.slots[0].material.is_none());
    assert!(from_properties(&fields, "Materials", 1).is_err());
    assert!(from_properties(&fields, "StaticMaterials", 2).is_err());
}

#[test]
fn installed_mesh_material_slots_resolve_actual_assets_and_source_slot_names() {
    let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
        return;
    };
    let mut container =
        crate::Container::open(&std::path::Path::new(&paks).join("pakchunk0-Windows.utoc"))
            .unwrap();
    for (path, asset, skeletal, slot, material_path) in [
        (
            "Meteorite/Content/Weapons/rifle/AssaultRifle/default/Mesh/SM_AssaultRifle_GunBody_M_Default.uasset",
            "SM_AssaultRifle_GunBody_M_Default",
            false,
            "MI_AssaultRifle_Default",
            "/Game/Weapons/Rifle/AssaultRifle/Default/Materials/MI_Rifle_Assault_Rifle_UDIM",
        ),
        (
            "Meteorite/Content/Characters/spartans/default/Mesh/SK_Spartans_Default.uasset",
            "SK_Spartans_Default",
            true,
            "MI_Chief_Armor",
            "/Game/Characters/Spartans/Default/Materials/MI_Chief_Armor",
        ),
    ] {
        let name = container
            .packages()
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(path))
            .unwrap()
            .name
            .clone();
        let bytes = container.read_package(&name).unwrap();
        let zen = ZenPackage::read(&bytes).unwrap();
        let export = zen.exports.iter().position(|e| e.name == asset).unwrap();
        let table = if skeletal {
            let (reference, _) = reference_skeleton::discover(&bytes, &zen.names, 4096).unwrap();
            let table = skeletal_discover(&zen, &bytes, export, reference, 1).unwrap();
            assert_eq!(table.offset.unwrap() + table.consumed, reference);
            table
        } else {
            let table = static_discover(&zen, &bytes, export, 1).unwrap();
            let (_, end) = extent(&zen, &bytes, export).unwrap();
            assert_eq!(table.offset.unwrap() + table.consumed, end);
            table
        };
        assert_eq!(table.slots.len(), 1);
        assert_eq!(table.slots[0].name, slot);
        assert!(
            matches!(&table.slots[0].material,Some(ObjectTarget::Package {package,..}) if package.eq_ignore_ascii_case(material_path))
        );
    }
}
