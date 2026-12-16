use super::*;

fn words(bytes: &mut Vec<u8>, values: &[u32]) {
    for value in values {
        bytes.extend(value.to_le_bytes());
    }
}

fn fixture() -> (ZenPackage, Vec<u8>) {
    let mut data = Vec::new();
    words(&mut data, &[0, 0, 1]); // no super, no children, one declared field
    words(&mut data, &[2, 0, 3, 0, 0, 2, 4]); // IntProperty, ActualName, objectflags0, arraydim2, elementsize4
    data.extend(0x2000u64.to_le_bytes()); // retain transient flag in declaration slots
    data.extend(0u16.to_le_bytes());
    words(&mut data, &[4, 0]);
    data.push(0); // None repnotify, replication condition
    words(&mut data, &[0, 0]); // zero logical/stored script size
    data.extend([0xaa, 0xbb]); // UClass tail is intentionally separate
    let mut bytes = crate::testing::build_package("Invented", "a_class", &data);
    let deps = u32::from_le_bytes(bytes[0x30..0x34].try_into().unwrap()) as usize;
    bytes[deps..deps + 4].fill(0);
    let mut zen = ZenPackage::read(&bytes).unwrap();
    zen.names
        .extend(["IntProperty".into(), "ActualName".into(), "None".into()]);
    zen.exports[0].super_ = ObjectIndex { raw: u64::MAX };
    (zen, bytes)
}

#[test]
fn typed_fields_preserve_fixed_array_slots_flags_and_native_boundary() {
    let (zen, bytes) = fixture();
    let class = read_native(&zen, &bytes, 0, 0).unwrap();
    assert_eq!(class.properties.len(), 1);
    assert_eq!(class.properties[0].name, "ActualName");
    assert_eq!(class.properties[0].array_dim, 2);
    assert_eq!(class.properties[0].flags, 0x2000);
    assert_eq!(
        class.native_offset + 2,
        zen.export_payload(&bytes, 0).unwrap().len()
    );
    let parent = Schema {
        name: "Parent".into(),
        fields: BTreeMap::from([(
            0,
            Property {
                name: "FirstPersonActorClass".into(),
                kind: PropertyType::Object,
            },
        )]),
    };
    let schema = schema(&class, &parent, &|_| Err("not needed".into())).unwrap();
    assert_eq!(schema.fields[&0].name, "ActualName[0]");
    assert_eq!(schema.fields[&1].name, "ActualName[1]");
    assert_eq!(schema.fields[&2].name, "FirstPersonActorClass");
}

#[test]
fn selected_unknown_types_remain_holes_without_shifting_parent_fields() {
    let (zen, bytes) = fixture();
    let mut class = read_native(&zen, &bytes, 0, 0).unwrap();
    class.properties[0].kind = Type::Unsupported("Int16Property".into());
    let parent = Schema {
        name: "Parent".into(),
        fields: BTreeMap::from([(
            4,
            Property {
                name: "Inherited".into(),
                kind: PropertyType::Bool,
            },
        )]),
    };
    let schema = schema(&class, &parent, &|_| Err("not needed".into())).unwrap();
    assert_eq!(schema.fields.len(), 1);
    assert_eq!(schema.fields[&6].name, "Inherited");
}

#[test]
fn malformed_metadata_and_truncated_field_body_refuse() {
    let (zen, mut bytes) = fixture();
    let payload = zen.header_size as usize;
    // Every declared metadata range before the script header is bounded.
    for len in 0..zen.export_payload(&bytes, 0).unwrap().len() - 2 {
        let mut partial = zen.exports[0].clone();
        partial.serial_size = len as u64;
        let mut copy = ZenPackage::read(&bytes).unwrap();
        copy.names = zen.names.clone();
        copy.exports[0] = partial;
        copy.exports[0].super_ = ObjectIndex { raw: u64::MAX };
        assert!(read_native(&copy, &bytes, 0, 0).is_err());
    }
    bytes[payload + 12..payload + 16].copy_from_slice(&0xffffu32.to_le_bytes());
    assert!(read_native(&zen, &bytes, 0, 0).is_err());
}

#[test]
fn installed_actor_class_declarations_are_read_without_instance_guessing() {
    let (Some(paks), Some(exe)) = (
        std::env::var_os("CAMPAIGN_EVOLVED_PAKS"),
        std::env::var_os("CAMPAIGN_EVOLVED_EXE"),
    ) else {
        return;
    };
    let paks = std::path::PathBuf::from(paks);
    let reflection = crate::reflection::recover(std::path::Path::new(&exe)).unwrap();
    let recovered = bindings::from_reflection(&reflection, &bindings::ue5_native_types()).unwrap();
    let scripts = ScriptObjects::open(&paks.join("global.utoc")).unwrap();
    let mut container = crate::Container::open(&paks.join("pakchunk0-Windows.utoc")).unwrap();
    let package=container.read_package("Meteorite/Content/Blueprints/Synchronization/Weapons/BP_AssaultRifle_WeaponActor.uasset").unwrap();
    let zen = ZenPackage::read(&package).unwrap();
    let class = zen
        .exports
        .iter()
        .enumerate()
        .find_map(|(index, export)| {
            scripts
                .class_path(export.class)
                .ok()
                .filter(|name| name == "/Script/Engine.BlueprintGeneratedClass")
                .map(|_| index)
        })
        .unwrap();
    let result = read(&zen, &package, class, &scripts, &recovered.schemas).unwrap();
    assert_eq!(result.properties.len(), 17);
    assert_eq!(result.properties[0].name, "UberGraphFrame");
    assert!(matches!(result.parent, Some(ObjectTarget::Package { .. })));
    assert!(matches!(
        result.default_object,
        Some(ObjectTarget::Export { .. })
    ));
    if let Some(out) = std::env::var_os("CAMPAIGN_EVOLVED_BLUEPRINT_OUT") {
        std::fs::write(out, serde_json::to_vec_pretty(&result).unwrap()).unwrap();
    }
}

#[test]
fn generated_vector_fields_use_the_same_verified_native_profile_as_reflected_fields() {
    let (zen, bytes) = fixture();
    let mut class = read_native(&zen, &bytes, 0, 0).unwrap();
    class.properties[0].name = "TestHitLocation".into();
    class.properties[0].array_dim = 1;
    class.properties[0].kind = Type::Struct(ObjectTarget::Script {
        raw: 0x4000_0000_0000_0001,
    });
    let resolve = |_: &ObjectTarget| Ok("Vector".to_owned());
    let unprofiled = schema(&class, &Schema::default(), &resolve).unwrap();
    assert_eq!(
        unprofiled.fields[&0].kind,
        PropertyType::Struct("Vector".into())
    );
    let native = bindings::ue5_native_types();
    let profiled = schema_with_native(&class, &Schema::default(), &resolve, &native).unwrap();
    assert_eq!(
        profiled.fields[&0].kind,
        PropertyType::Vector {
            double: true,
            components: 3
        }
    );
    class.properties[0].kind = Type::Array(Box::new(class.properties[0].kind.clone()));
    let array = schema_with_native(&class, &Schema::default(), &resolve, &native).unwrap();
    assert_eq!(
        array.fields[&0].kind,
        PropertyType::Array(Box::new(PropertyType::Vector {
            double: true,
            components: 3
        }))
    );
}
