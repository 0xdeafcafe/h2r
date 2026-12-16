use super::*;

#[test]
fn typed_zero_names_and_objects_are_optional_but_not_required_socket_names() {
    // bindings::decode type-normalizes zero-masked Name/Object properties.
    let name = Value::Text("None".into());
    let target = Value::Object(None);
    assert_eq!(text(Some(&name)).unwrap().as_deref(), Some("None"));
    assert_eq!(object(Some(&target)).unwrap(), None);
    assert!(required_name(Some(&name), "SocketName").is_err());
    assert!(required_name(Some(&Value::Text(String::new())), "BoneName").is_err());
    // A generic compound zero is not silently relabelled as a typed reference.
    assert!(text(Some(&Value::Zero)).is_err());
    assert!(object(Some(&Value::Zero)).is_err());
}

#[test]
fn typed_component_frames_preserve_rotator_axes_and_omissions() {
    assert_eq!(vector(None).unwrap(), None);
    assert_eq!(vector(Some(&Value::Zero)).unwrap(), Some([0.; 3]));
    let bytes = [10f64, 90., -5.]
        .into_iter()
        .flat_map(f64::to_le_bytes)
        .collect();
    assert_eq!(
        vector(Some(&Value::Bytes(bytes))).unwrap(),
        Some([10., 90., -5.])
    );
    assert!(vector(Some(&Value::Bytes(vec![0; 12]))).is_err());
    assert!(vector(Some(&Value::Array(vec![Value::Number(f64::NAN); 3]))).is_err());
}

#[test]
fn installed_source_socket_and_arms_component_frame_evidence() {
    let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
        return;
    };
    let Some(defs) = std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS") else {
        return;
    };
    let Some(exe) = std::env::var_os("CAMPAIGN_EVOLVED_EXE") else {
        return;
    };
    let paks = std::path::Path::new(&paks);
    let metadata = Metadata::open(&paks.join("global.utoc"), std::path::Path::new(&exe)).unwrap();
    let mut assets = Assets::open(
        &paks.join("pakchunk0-Windows.utoc"),
        std::path::Path::new(&defs),
        128 << 20,
    )
    .unwrap();
    let mut pak = campaign_evolved_map::Pak::open(&paks.join("pakchunk0-Windows.pak")).unwrap();
    let config = campaign_evolved_map::project_config::ProjectConfig::from_pak(
        &mut pak,
        "Meteorite",
        "Windows",
    )
    .unwrap();
    let pawn = visual_source::project_default_pawn(&mut assets, &metadata, &config).unwrap();
    let frames = player_component_frames(&mut assets, &metadata, &pawn).unwrap();
    assert!(!frames.is_empty());
    // This explicit fixture identifies the installed skeleton under test.
    // Production skeleton_sockets follows the caller's resolved source target.
    let package = assets
        .package("/Game/Characters/SpartansFP/Common/Skeleton/SKEL_SpartansFP")
        .unwrap();
    let export = package
        .zen
        .exports
        .iter()
        .position(|e| e.name == "SKEL_SpartansFP")
        .unwrap();
    let skeleton = ResolvedObject {
        package: package.name.clone(),
        export,
        target: ObjectTarget::Export {
            index: export,
            name: package.zen.exports[export].name.clone(),
        },
    };
    let sockets = skeleton_sockets(&mut assets, &metadata, &skeleton).unwrap();
    let primary = sockets
        .iter()
        .find(|socket| socket.name == "PrimaryWeapon")
        .unwrap();
    assert_eq!(primary.bone, "WeaponOffset_M");
    assert!(primary.rotation.is_none());
    assert_eq!(
        frames.len(),
        2,
        "typed arms parent resolves to the source camera component"
    );
    assert_eq!(
        frames[0].parent_property.as_deref(),
        Some("ParentComponentReference.ComponentProperty=CameraComponent")
    );
    assert!(frames[0].rotation.is_none());
    let camera_rotation = frames[1]
        .rotation
        .expect("source camera rotation is serialized");
    assert!((camera_rotation[1] + 90.).abs() < 1e-5);
    let camera_position = frames[1]
        .location
        .expect("source camera offset is serialized");
    assert!((camera_position[2] + 33.95604753040956).abs() < 1e-8);
    if let Some(path) = std::env::var_os("CAMPAIGN_EVOLVED_COMPONENT_FRAME_REPORT") {
        let report = serde_json::json!({"frames":frames.iter().map(|f|serde_json::json!({"package":f.owner.package,"export":f.owner.export,"class":f.class,"location":f.location,"rotation_pitch_yaw_roll":f.rotation,"scale":f.scale,"attach_parent":f.attach_parent,"attach_parent_owner":f.attach_parent_owner,"parent_property":f.parent_property,"attach_socket":f.attach_socket,"fields":f.fields})).collect::<Vec<_>>(),"sockets":sockets.iter().map(|s|serde_json::json!({"package":s.owner.package,"export":s.owner.export,"name":s.name,"bone":s.bone,"location":s.location,"rotation_pitch_yaw_roll":s.rotation,"scale":s.scale,"fields":s.fields})).collect::<Vec<_>>()});
        std::fs::write(path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    }
}

#[test]
fn installed_first_person_weapon_component_class_frames() {
    let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
        return;
    };
    let Some(defs) = std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS") else {
        return;
    };
    let Some(exe) = std::env::var_os("CAMPAIGN_EVOLVED_EXE") else {
        return;
    };
    let paks = std::path::Path::new(&paks);
    let metadata = Metadata::open(&paks.join("global.utoc"), std::path::Path::new(&exe)).unwrap();
    let mut assets = Assets::open(
        &paks.join("pakchunk0-Windows.utoc"),
        std::path::Path::new(&defs),
        256 << 20,
    )
    .unwrap();
    let mut report = Vec::new();
    for path in [
        "objects\\weapons\\rifle\\assault_rifle\\assault_rifle",
        "objects\\weapons\\pistol\\magnum\\magnum",
        "objects\\weapons\\rifle\\shotgun\\shotgun",
        "objects\\weapons\\rifle\\sniper_rifle\\sniper_rifle",
    ] {
        let object = campaign_evolved_tags::TagRef {
            group: "weap".into(),
            path: path.into(),
        };
        let source = assets.tag(&object).unwrap();
        // Match objects_visual::explicit_variant's installed import profile:
        // an explicitly serialized empty variant selects the authored named
        // "default" variant. Missing names and nonempty choices stay distinct;
        // this diagnostic never chooses the first cosmetic entry.
        let explicit_variant = source
            .root
            .structure("item")
            .and_then(|item| item.structure("object"))
            .and_then(|object| object.string_id_text("default model variant"))
            .filter(|name| name.is_empty())
            .map(|_| "default");
        let plan = visual_source::plan(&mut assets, &metadata, &object, explicit_variant).unwrap();
        let mut components = Vec::new();
        for first in plan.first_person {
            for component in first.components {
                let evidence = component_class_properties(&mut assets, &metadata, &component);
                let properties = match &evidence {
                    Ok(evidence) => {
                        serde_json::json!({"package":evidence.class.package,"export":evidence.class.export,"properties":evidence.properties.iter().map(|(name,property)|{
                        let value=match property {Ok(Some(property))=>serde_json::json!({"owner_package":property.owner.package,"owner_export":property.owner.export,"owner_target":property.owner.target,"value":property.value}),Ok(None)=>serde_json::Value::Null,Err(error)=>serde_json::json!({"error":error})};(name.clone(),value)
                    }).collect::<BTreeMap<_,_>>()})
                    }
                    Err(error) => serde_json::json!({"error":error}),
                };
                components.push(serde_json::json!({"representation":first.index,"kind":component.binding.kind,"mesh":component.binding.asset,"parent_bone":component.parent_bone,"runtime_transform":component.transform.as_ref().map(|t|serde_json::json!({"rotation":t.rotation,"translation":t.translation,"scale":t.scale})),"declared_class":component.binding.fields.get("Class"),"class_default_evidence":properties}));
            }
        }
        assert!(
            !components.is_empty(),
            "selected weapon has actual first-person components"
        );
        report.push(serde_json::json!({"weapon":path,"components":components}));
    }
    if let Some(path) = std::env::var_os("CAMPAIGN_EVOLVED_WEAPON_COMPONENT_FRAME_REPORT") {
        std::fs::write(path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    }
}
