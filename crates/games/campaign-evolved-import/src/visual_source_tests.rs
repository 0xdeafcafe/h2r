use super::*;
use campaign_evolved_tags::{Field, Value as TagValue};

#[test]
fn owner_view_exclusion_requires_explicit_true() {
    assert!(explicitly_owner_hidden(&Value::Bool(true)));
    for value in [Value::Bool(false), Value::Zero, Value::Unsigned(1), Value::Text("true".into())] {
        assert!(!explicitly_owner_hidden(&value));
    }
}

fn row(values: Vec<(&str, TagValue)>) -> Struct {
    Struct {
        fields: values
            .into_iter()
            .map(|(name, value)| Field {
                name: name.into(),
                ty: String::new(),
                definition: String::new(),
                value,
            })
            .collect(),
    }
}
fn text(value: &str) -> TagValue {
    TagValue::StringIdText {
        id: 0,
        bytes: value.as_bytes().to_vec(),
    }
}
fn array(values: &[f64]) -> Value {
    Value::Array(values.iter().map(|v| Value::Number(*v)).collect())
}

#[test]
fn source_variant_identity_uses_text_even_when_numeric_id_is_zero() {
    let source = row(vec![("default model variant", text("twenty_001"))]);
    assert_eq!(variant_name(&source, None).unwrap(), "twenty_001");
    assert_eq!(
        variant_name(&source, Some("authored_alternate")).unwrap(),
        "authored_alternate"
    );
    assert!(
        variant_name(&row(vec![("default model variant", text(""))]), None)
            .unwrap_err()
            .contains("empty")
    );
    assert!(
        variant_name(
            &row(vec![("default model variant", TagValue::StringId(0))]),
            None
        )
        .is_err()
    );
}

#[test]
fn static_attachment_preserves_named_parent_negative_scale_and_zero_translation() {
    let mut fields = BTreeMap::from([
        ("ParentBoneName".into(), Value::Text("Magazine_M".into())),
        (
            "Transform".into(),
            Value::Fields(BTreeMap::from([
                ("Rotation".into(), array(&[0., 0., 0., 1.])),
                ("Translation".into(), Value::Zero),
                ("Scale3D".into(), array(&[-1., 2., 3.])),
            ])),
        ),
    ]);
    let target = ObjectTarget::Soft {
        package: "/Game/Declared/Mesh".into(),
        asset: "Mesh".into(),
        sub_path: String::new(),
    };
    let mut binding = ComponentBinding {
        kind: bindings::ComponentKind::Static,
        asset: target,
        materials: Vec::new(),
        fields: fields.clone(),
    };
    let (parent, transform) = component_details(&binding).unwrap();
    assert_eq!(parent.as_deref(), Some("Magazine_M"));
    let transform = transform.unwrap();
    assert_eq!(transform.translation, [0.; 3]);
    assert_eq!(transform.scale, [-1., 2., 3.]);
    fields.insert("Transform".into(), Value::Zero);
    binding.fields = fields;
    assert!(component_details(&binding).is_err());
}

#[test]
fn root_model_reference_is_taken_only_from_the_object_struct() {
    let model = TagRef {
        path: "objects\\actual\\model".into(),
        group: "hlmt".into(),
    };
    let unrelated = TagRef {
        path: "objects\\other\\model".into(),
        group: "hlmt".into(),
    };
    let source = Tag {
        group: "weap".into(),
        version: 1,
        root: row(vec![
            ("model", TagValue::TagReference(unrelated)),
            (
                "item",
                TagValue::Struct(Box::new(row(vec![(
                    "object",
                    TagValue::Struct(Box::new(row(vec![
                        ("model", TagValue::TagReference(model.clone())),
                        ("default model variant", text("authored")),
                    ]))),
                )]))),
            ),
        ]),
    };
    assert_eq!(
        reference(object_fields(&source).unwrap(), "model", "hlmt").unwrap(),
        model
    );
    assert!(reference(object_fields(&source).unwrap(), "model", "skel").is_err());
}

#[test]
fn installed_source_object_plans_resolve_declared_actor_components() {
    let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
        return;
    };
    let Some(definitions) = std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS") else {
        return;
    };
    let Some(executable) = std::env::var_os("CAMPAIGN_EVOLVED_EXE") else {
        return;
    };
    let paks = Path::new(&paks);
    let metadata = Metadata::open(&paks.join("global.utoc"), Path::new(&executable)).unwrap();
    let mut assets = Assets::open(
        &paks.join("pakchunk0-Windows.utoc"),
        Path::new(&definitions),
        512 << 20,
    )
    .unwrap();
    let mut render_evidence = Vec::new();
    for (group, path) in [
        (
            "weap",
            "objects\\weapons\\rifle\\assault_rifle\\assault_rifle",
        ),
        ("weap", "objects\\weapons\\pistol\\magnum\\magnum"),
        ("weap", "objects\\weapons\\rifle\\shotgun\\shotgun"),
        ("weap", "objects\\weapons\\rifle\\sniper_rifle\\sniper_rifle"),
        ("bipd", "objects\\characters\\spartans\\spartans"),
    ] {
        let source = TagRef {
            group: group.into(),
            path: path.into(),
        };
        let tag = assets.tag(&source).unwrap();
        let default = object_fields(&tag)
            .unwrap()
            .string_id_text("default model variant")
            .unwrap();
        // A nonempty source choice takes priority; the port profile's explicit
        // default applies only to a blank source default, never by row order.
        let explicit = default.is_empty().then_some("default");
        let plan = plan(&mut assets, &metadata, &source, explicit)
            .unwrap_or_else(|why| panic!("{path}: {why}"));
        if std::env::var_os("CAMPAIGN_EVOLVED_COMPONENT_RENDER_REPORT").is_some() {
            for (context, components) in std::iter::once(("world".to_owned(), &plan.components))
                .chain(plan.first_person.iter().map(|fp| (format!("first_person_{}", fp.index), &fp.components))) {
                for component in components {
                    let mut defaults = Vec::new();
                    if let Some(Value::Object(Some(target))) = component.binding.fields.get("Class") {
                        let owner = assets.package(&component.owner.package).unwrap();
                        match resolve_object(&mut assets, &owner, target) {
                            Ok((_, class)) => {
                                for property in ["bRenderInMainPass", "bHiddenInGame", "bVisible", "bOwnerNoSee", "bOnlyOwnerSee", "CastShadow", "bCastHiddenShadow", "bRenderInDepthPass", "ComponentTags"] {
                                    let result = actor_property(&mut assets, &metadata, &class, property);
                                    defaults.push(serde_json::json!({"property":property,"value":result.map(|value|value.map(|value|serde_json::json!({"owner":value.owner.target,"value":value.value})))}));
                                }
                            }
                            Err(error) => defaults.push(serde_json::json!({"class_resolution_error":error})),
                        }
                    }
                    render_evidence.push(serde_json::json!({"object":path,"context":context,
                        "owner":component.owner.target,"owner_package":component.owner.package,
                        "asset":component.binding.asset,"fields":component.binding.fields,"class_defaults":defaults}));
                }
            }
        }
        assert!(!plan.components.is_empty());
        assert_eq!(plan.model.group, "hlmt");
        assert_eq!(plan.skeleton.group, "skel");
        for component in &plan.components {
            assert!(!component.region.is_empty());
            assert!(!component.permutation.is_empty());
            assert!(matches!(
                component.binding.asset,
                ObjectTarget::Soft { .. }
                    | ObjectTarget::Package { .. }
                    | ObjectTarget::Export { .. }
            ));
        }
        if group == "weap" {
            assert_eq!(plan.weapon_handle_node.as_deref(), assets.tag(&source).unwrap().root.string_id_text("handle node").filter(|name| !name.is_empty() && *name != "None"));
            assert!(!plan.first_person.is_empty());
            let primary = plan.first_person.iter().find(|fp| fp.index == 0).unwrap();
            assert!(
                primary.actor.is_some(),
                "source FP actor remains unresolved: {:?}",
                primary.gaps
            );
            assert!(
                !primary.components.is_empty(),
                "source FP components remain unresolved: {:?}",
                primary.gaps
            );
            let skeleton = primary.skeleton.as_ref()
                .unwrap_or_else(|| panic!("{path}: source FP0 skeleton missing: {:?}", primary.gaps));
            for component in &primary.components {
                if let Ok(Some(property)) = component_owner_hidden(&mut assets, &metadata, component) {
                    assert!(!explicitly_owner_hidden(&property.value), "{path}: owner-hidden component retained: {:?}", component.binding.asset);
                }
            }
            assert_eq!(skeleton.group, "skel");
            assets.tag(skeleton).unwrap_or_else(|why| panic!("{path}: source FP0 skeleton: {why}"));
            let graph = &primary.animation.as_ref()
                .unwrap_or_else(|| panic!("{path}: source FP0 graph missing: {:?}", primary.gaps)).graph;
            assert_eq!(graph.group, "jmad");
            assets.tag(graph).unwrap_or_else(|why| panic!("{path}: source FP0 graph: {why}"));
        }
    }
    if let Some(path) = std::env::var_os("CAMPAIGN_EVOLVED_COMPONENT_RENDER_REPORT") {
        let path = Path::new(&path);
        if let Some(parent) = path.parent() { std::fs::create_dir_all(parent).unwrap(); }
        std::fs::write(path, serde_json::to_vec_pretty(&render_evidence).unwrap()).unwrap();
    }
}

#[test]
fn installed_source_pawn_hands_follow_component_and_representation_bindings() {
    let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
        return;
    };
    let Some(definitions) = std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS") else {
        return;
    };
    let Some(executable) = std::env::var_os("CAMPAIGN_EVOLVED_EXE") else {
        return;
    };
    let paks = Path::new(&paks);
    let metadata = Metadata::open(&paks.join("global.utoc"), Path::new(&executable)).unwrap();
    let mut assets = Assets::open(
        &paks.join("pakchunk0-Windows.utoc"),
        Path::new(&definitions),
        512 << 20,
    )
    .unwrap();
    let mut pak = campaign_evolved_map::Pak::open(&paks.join("pakchunk0-Windows.pak")).unwrap();
    let config = campaign_evolved_map::project_config::ProjectConfig::from_pak(
        &mut pak,
        "Meteorite",
        "Windows",
    )
    .unwrap();
    let pawn = project_default_pawn(&mut assets, &metadata, &config).unwrap();
    let globals = TagRef {
        group: "matg".into(),
        path: "globals\\globals".into(),
    };
    let player = TagRef {
        group: "bipd".into(),
        path: "objects\\characters\\spartans\\spartans".into(),
    };
    let hands = player_hands(&mut assets, &metadata, &pawn, &globals, &player, "default").unwrap();
    let gun_marker = player_gun_marker(&mut assets, &player).unwrap();
    assert!(!hands.is_empty());
    let socket = first_person_weapon_socket(&mut assets, &metadata, &pawn);
    if let Some(path) = std::env::var_os("CAMPAIGN_EVOLVED_HANDS_BINDING_REPORT") {
        let report = serde_json::json!({
            "pawn":{"package":pawn.package,"export":pawn.export,"target":pawn.target},
            "player_gun_marker":{"player":player.path,"field":"unit.additional nodes.preferred_gun_node","value":gun_marker},
            "first_person_weapon_socket":socket.as_ref().map(String::as_str).map_err(String::as_str),
            "socket_property":actor_property(&mut assets,&metadata,&pawn,"FirstPersonWeaponSocketAttachmentName").unwrap().map(|property|serde_json::json!({"owner":property.owner.target,"value":property.value})),
            "representations":hands.iter().map(|plan|serde_json::json!({
                "representation":plan.representation,"hands_model":plan.model.path,"hands_skeleton":plan.skeleton.path,
                "hands_variant":plan.variant,"hands_selections":plan.selections,
                "appearance_model":plan.appearance_model.path,"appearance_variant":plan.appearance_variant,
                "appearance_selections":plan.appearance_selections,
            })).collect::<Vec<_>>(),
        });
        let path = Path::new(&path);
        if let Some(parent) = path.parent() { std::fs::create_dir_all(parent).unwrap(); }
        std::fs::write(path,serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    }
    let _socket = socket.expect("source pawn must declare its first-person weapon socket");
    for plan in hands {
        assert_eq!(plan.model.group, "hlmt");
        assert_eq!(plan.skeleton.group, "skel");
        assert!(!plan.components.is_empty());
        assert!(!plan.selections.is_empty());
        assert_eq!(
            plan.model.path,
            "objects\\characters\\spartans_fp\\spartans_fp"
        );
        assert_eq!(
            plan.appearance_model.path,
            "objects\\characters\\spartans\\spartans"
        );
        assert_ne!(plan.model, plan.appearance_model);
        assert!(
            plan.appearance_selections
                .iter()
                .any(|(region, _)| region == "body")
        );
        assert!(
            plan.selections
                .iter()
                .any(|(region, _)| region == "default")
        );
    }
}
