//! Boundary checks across the tag classes installed in E10 and the shared pool.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use campaign_evolved_map::Container;
use campaign_evolved_tags::{Definitions, Struct, Value, decode, read_tag};

const SCORPION_GRAPH: &str =
    "Meteorite/Content/Tags/objects/vehicles/human/scorpion/scorpion-model_animation_graph.uasset";

#[test]
fn campaign_evolved_installed_spartan_skeleton_preserves_serialized_names() {
    let (Some(paks), Some(definitions)) = (
        std::env::var_os("CAMPAIGN_EVOLVED_PAKS"),
        std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS"),
    ) else {
        return;
    };
    let defs = Definitions::load_dir(&PathBuf::from(definitions)).unwrap();
    let mut container =
        Container::open(&PathBuf::from(paks).join("pakchunk0-Windows.utoc")).unwrap();
    let tag = read_tag(
        &mut container,
        "Meteorite/Content/Tags/objects/Characters/spartans/spartans-skeleton_model.uasset",
        &defs,
    )
    .unwrap();
    assert_eq!(tag.group, "skel");
    let regions = tag.root.block("regions").unwrap();
    assert_eq!(regions[0].string_id("name"), Some(0));
    assert_eq!(regions[0].string_id_text("name"), Some("body"));
    let nodes = tag.root.block("nodes").unwrap();
    assert_eq!(nodes.len(), 122);
    assert!(
        nodes
            .iter()
            .any(|node| node.string_id_text("name") == Some("root_m"))
    );
    assert!(
        nodes
            .iter()
            .any(|node| node.string_id_text("name") == Some("head_m"))
    );
    assert_eq!(tag.root.block("marker groups").unwrap().len(), 70);
}

fn raw_fields(record: &Struct, fields: &mut BTreeSet<String>) {
    for field in &record.fields {
        match &field.value {
            Value::Raw(bytes) => {
                assert!(
                    matches!(
                        (field.ty.as_str(), bytes.len()),
                        ("custom", 0) | ("tag_resource", 20)
                    ),
                    "unexpected raw field: {} ({})",
                    field.name,
                    field.ty
                );
                fields.insert(format!(
                    "{} ({}, {} bytes)",
                    field.name,
                    field.ty,
                    bytes.len()
                ));
            }
            Value::Struct(record) => raw_fields(record, fields),
            Value::Block(records) | Value::Array(records) => {
                for record in records {
                    raw_fields(record, fields);
                }
            }
            _ => {}
        }
    }
}

#[test]
fn installed_tag_classes() {
    let (Some(paks), Some(definitions)) = (
        std::env::var_os("CAMPAIGN_EVOLVED_PAKS"),
        std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS"),
    ) else {
        return;
    };
    let paks = PathBuf::from(paks);
    let defs = Definitions::load_dir(&PathBuf::from(definitions)).unwrap();
    let mut failures = Vec::new();
    for (pool, expected_classes) in [(510, 5), (0, 96)] {
        let path = paks.join(format!("pakchunk{pool}-Windows.utoc"));
        let mut container = Container::open(&path).unwrap();
        let assets: BTreeSet<_> = container
            .packages()
            .iter()
            .filter_map(|package| package.name.strip_suffix(".uasset"))
            .collect();
        let mut samples = BTreeMap::new();
        for package in container.packages() {
            let Some(stem) = package.name.strip_suffix(".ubulk") else {
                continue;
            };
            if !stem.starts_with("Tags/") && !stem.starts_with("Meteorite/Content/Tags/") {
                continue;
            }
            let Some((_, class)) = stem.rsplit('/').next().unwrap().rsplit_once('-') else {
                continue;
            };
            if !assets.contains(stem) {
                continue;
            }
            let sample = (package.size, package.name.as_str());
            let best = samples.entry(class).or_insert(sample);
            *best = (*best).min(sample);
        }
        assert_eq!(samples.len(), expected_classes, "{}", path.display());
        let samples: Vec<_> = samples
            .into_iter()
            .map(|(class, (size, name))| (class.to_owned(), size, name.to_owned()))
            .collect();

        for (class, size, name) in samples {
            let payload = container.read_package(&name).unwrap();
            assert_eq!(payload.len() as u64, size);
            let group: String = payload[0x30..0x34]
                .iter()
                .rev()
                .map(|&byte| char::from(byte))
                .collect();
            let version = u32::from_le_bytes(payload[0x34..0x38].try_into().unwrap());
            let result = defs
                .get(&group)
                .ok_or_else(|| format!("no definition for {group:?}"))
                .and_then(|def| decode(&payload, def).map_err(|error| error.to_string()));
            let outcome = match result {
                Ok(tag) => {
                    let mut raw = BTreeSet::new();
                    raw_fields(&tag.root, &mut raw);
                    format!("yes|{}", raw.into_iter().collect::<Vec<_>>().join(", "))
                }
                Err(error) => {
                    failures.push(format!("{name}: {error}"));
                    format!("no|{error}")
                }
            };
            println!("BREADTH|{pool}|{class}|{group}|{version}|{size}|{outcome}");
        }

        if pool == 0 {
            let graph = read_tag(&mut container, SCORPION_GRAPH, &defs).unwrap();
            let groups = graph.root.block("tag resource groups").unwrap();
            assert_eq!(groups.len(), 10);
            let resource = groups[0].structure("tag_resource").unwrap();
            let members = resource.block("group_members").unwrap();
            assert_eq!(members.len(), 5);
            assert_eq!(members[0].data("animation_data").unwrap().len(), 299_668);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
