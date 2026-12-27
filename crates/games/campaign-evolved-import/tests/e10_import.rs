use std::path::Path;

use content_kit::stage::kit;
use campaign_evolved_import::source::{
    SourceAsset, SourceBsp, SourceKillTrigger, SourcePlacement, SourceScenario, SourceStart,
    SourceVolume,
};
use campaign_evolved_import::{
    BspGeometry, LevelGeometry, MaterialGeometry, game, import_e10_with_scenario,
};
use h1_campaign::scenario::{BSPS, STARTING_LOCATIONS, TRIGGER_VOLUMES};
use h1_convert::shad::{ONE_ALPHA_ENV, TEX_BUMP};
use level_store::{LevelEntry, LevelKind, View};
use map::{CacheType, FourCC};
use tags::repo::store::Manifest;
use tags::repo::{Body, LooseTag, Node, Region, TagKey, TagRepo, TagSource, Tree, Value, closure};

tag_defs_data::install_for_tests!();

fn array(size: usize, fields: Vec<(u32, Value)>) -> Node {
    let mut node = Node {
        bytes: vec![0; size],
        size: size as u32,
        count: 1,
        align: 4,
        fields,
    };
    for (offset, value) in &node.fields {
        if matches!(value, Value::Block(_)) {
            let at = *offset as usize;
            node.bytes[at..at + 4].copy_from_slice(&1u32.to_le_bytes());
        }
    }
    node
}

fn put(repo: &mut TagRepo, key: TagKey, nodes: Vec<Node>) {
    repo.put(&LooseTag {
        key,
        body: Body::Tree(Tree {
            nodes,
            ..Default::default()
        }),
    })
    .unwrap();
}

fn fixture_store(path: &Path) -> TagKey {
    let mut repo = TagRepo::create(path).unwrap();
    let globals = TagKey::new(FourCC(*b"matg"), "globals\\globals");
    repo.write_manifest(&Manifest {
        map: "single_player_shared".into(),
        name: "single_player_shared".into(),
        cache_type: 4, // single-player shared cache
        globals: Some(globals.clone()),
        ..Default::default()
    })
    .unwrap();
    put(
        &mut repo,
        globals,
        vec![
            array(0x158, vec![(0x150, Value::Block(1))]),
            array(
                0xb4,
                vec![(0, Value::String(kit::floor_material().to_owned()))],
            ),
        ],
    );
    let mut player = array(0x274, vec![]);
    player.bytes[0x268..0x26c].copy_from_slice(&0.75f32.to_le_bytes());
    player.bytes[0x270..0x274].copy_from_slice(&0.25f32.to_le_bytes());
    put(
        &mut repo,
        TagKey::new(kit::BIPD, "objects\\characters\\masterchief\\masterchief"),
        vec![player],
    );
    for stem in [TEX_BUMP.stem, ONE_ALPHA_ENV.stem] {
        put(
            &mut repo,
            TagKey::new(kit::STEM, stem),
            vec![array(4, vec![])],
        );
    }
    for fixed in kit::FIXED {
        let mut image = array(8, vec![]);
        image.bytes[4..8].copy_from_slice(&[4, 0, 4, 0]);
        put(
            &mut repo,
            TagKey::new(kit::BITM, fixed.path()),
            vec![array(0x4c, vec![(0x44, Value::Block(1))]), image],
        );
    }
    let scenery = TagKey::new(FourCC(*b"scen"), "halo1\\scenery\\fixture\\fixture");
    put(&mut repo, scenery.clone(), vec![array(4, vec![])]);
    put(
        &mut repo,
        TagKey::new(
            FourCC(*b"scen"),
            r"halo1\scenery\teleporter_shield\teleporter",
        ),
        vec![array(4, vec![])],
    );
    scenery
}

fn block(tree: &Tree, offset: u32) -> &Node {
    tree.nodes[0]
        .fields
        .iter()
        .find_map(|(at, field)| match field {
            Value::Block(index) if *at == offset => Some(&tree.nodes[*index as usize]),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing scenario block at {offset:#x}"))
}

#[test]
fn invented_e10_geometry_and_scenario_reach_the_level_store() {
    let folder = tempfile::tempdir().unwrap();
    let scenery = fixture_store(folder.path());
    let mut bsps = vec![BspGeometry {
        name: "invented".into(),
        materials: vec![MaterialGeometry {
            name: "floor".into(),
            triangles: vec![
                [[-6.0, -4.0, 0.0], [6.0, -4.0, 0.0], [6.0, 4.0, 0.0]],
                [[-6.0, -4.0, 0.0], [6.0, 4.0, 0.0], [-6.0, 4.0, 0.0]],
            ],
        }],
    }];
    let mut away = bsps[0].clone();
    away.name = "away".into();
    for point in away.materials[0].triangles.iter_mut().flatten() {
        point[0] += 20.0;
    }
    bsps.insert(0, away);
    let geometry = LevelGeometry::Authored(bsps);
    let placement = |index, name: &str| SourcePlacement {
        block: "scenery",
        index,
        name_index: -1,
        asset: Some(SourceAsset {
            group: "scen".into(),
            path: format!("scenery\\{name}\\{name}"),
        }),
        position: [1.0, 1.0, 0.0],
        rotation: [0.0; 3],
        scale: 1.0,
        placement_flags: 0,
    };
    let mut scenario = SourceScenario {
        bsps: vec![SourceBsp {
            structure: "levels\\fixture\\invented".into(),
            lighting: "levels\\fixture\\invented".into(),
            bounds: [[-6.0, 6.0], [-4.0, 4.0], [0.0, 3.0]],
        }],
        zones: vec![],
        starts: vec![SourceStart {
            position: [2.0, -1.0, 0.125],
            facing: 1.25,
            pitch: 0.0,
            insertion: 0,
            slot: 0,
        }],
        volumes: vec![SourceVolume {
            name_id: Some(19),
            object_name: -1,
            kind: 0,
            position: [1.0, 2.0, 0.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            extents: [1.0, 1.0, 2.0],
            sector: vec![],
        }],
        kill_triggers: vec![SourceKillTrigger {
            volume: 0,
            flags: 0,
        }],
        object_names: vec![],
        placements: vec![placement(0, "fixture"), placement(1, "missing")],
        campaign: Default::default(),
    };
    scenario.bsps.insert(
        0,
        SourceBsp {
            structure: "levels\\fixture\\away".into(),
            lighting: "levels\\fixture\\away".into(),
            bounds: [[14.0, 26.0], [-4.0, 4.0], [0.0, 3.0]],
        },
    );

    let mut shield = placement(2, "shield");
    shield.asset.as_mut().unwrap().path =
        r"objects\props\covenant\cov_portable_shield\cov_portable_shield".into();
    scenario.placements.push(shield);
    let report = import_e10_with_scenario(folder.path(), &geometry, &scenario).unwrap();
    assert_eq!(report.bsps, 2);
    assert_eq!(report.triangles, 4);
    assert!(report.collision_surfaces > 0);
    assert!(!report.revision.is_empty());
    assert_eq!(report.placements["scenery"].placed, 2);
    assert_eq!(report.placements["scenery"].substituted, 1);
    assert_eq!(
        report.substitutions.values().copied().collect::<Vec<_>>(),
        vec![1]
    );
    assert_eq!(report.placements["scenery"].omitted, 1);
    assert_eq!(
        report
            .losses
            .get("scenery: no Halo 1 counterpart for scenery\\missing\\missing"),
        Some(&1)
    );
    let entry = LevelEntry::read_in(game(), folder.path(), "e10")
        .unwrap()
        .unwrap();
    assert_eq!(entry.kind, LevelKind::Campaign);

    let mut repo = TagRepo::gameplay(folder.path(), CacheType::Campaign).unwrap();
    let mut view = View::new(&mut repo, &entry.variants);
    let imported = closure(&mut view, std::slice::from_ref(&entry.scenario)).unwrap();
    assert!(imported.missing.is_empty());
    assert!(imported.get(&scenery).is_some());
    let tree = imported.get(&entry.scenario).unwrap().tree().unwrap();
    let starts = block(tree, STARTING_LOCATIONS);
    assert_eq!(starts.count, 1);
    assert_eq!(&starts.bytes[0x12..0x14], &0u16.to_le_bytes());
    for (word, value) in scenario.starts[0]
        .position
        .into_iter()
        .chain([scenario.starts[0].facing])
        .enumerate()
    {
        assert_eq!(&starts.bytes[word * 4..word * 4 + 4], &value.to_le_bytes());
    }
    let volumes = block(tree, TRIGGER_VOLUMES);
    assert_eq!(volumes.count, 1);
    assert_eq!(&volumes.bytes[0x28..0x2c], &2f32.to_le_bytes());
    assert_eq!(&volumes.bytes[0x40..0x42], &0u16.to_le_bytes());
    assert_eq!(block(tree, 0x230).bytes, 0u16.to_le_bytes());
    let (placements, palette, _) = tags::object::OBJECT_TYPES[6].placement.unwrap();
    assert_eq!(block(tree, u32::from(placements)).count, 2);
    assert_eq!(block(tree, u32::from(palette)).count, 2);
    let bsps = block(tree, BSPS);
    assert_eq!(bsps.count, 2);
    assert!(matches!(
        bsps.fields.iter().find(|(offset, _)| *offset == 0x14),
        Some((_, Value::Ref(key))) if key.path.ends_with("\\0_invented\\0_invented")
    ));
    let bsp = imported
        .tags
        .iter()
        .find(|tag| tag.key.group == kit::SBSP)
        .unwrap()
        .tree()
        .unwrap();
    assert_eq!(bsp.region, Region::Bsp);
    let lightmap = imported
        .tags
        .iter()
        .find(|tag| tag.key.group == kit::LTMP)
        .unwrap();
    assert_eq!(lightmap.tree().unwrap().region, Region::Bsp);
    assert!(
        imported
            .tags
            .iter()
            .filter_map(LooseTag::tree)
            .flat_map(|tree| &tree.raws)
            .any(|raw| { !view.raw(raw).unwrap().is_empty() })
    );

    let mut wide = campaign_evolved_convert::stand_in().bsps.remove(0);
    wide.name = "invented".into();
    scenario.bsps.remove(0);
    import_e10_with_scenario(
        folder.path(),
        &LevelGeometry::CollisionDerived(vec![wide]),
        &scenario,
    )
    .unwrap();
    let entry = LevelEntry::read_in(game(), folder.path(), "e10")
        .unwrap()
        .unwrap();
    let mut repo = TagRepo::gameplay(folder.path(), CacheType::Campaign).unwrap();
    let mut view = View::new(&mut repo, &entry.variants);
    let imported = closure(&mut view, &[entry.scenario]).unwrap();
    assert!(imported.missing.is_empty());
    let bsp = imported
        .tags
        .iter()
        .find(|tag| tag.key.group == kit::SBSP)
        .unwrap();
    let wide = view
        .read(&TagKey::new(FourCC(*b"wgeo"), &bsp.key.path))
        .unwrap()
        .unwrap();
    let tree = wide.tree().unwrap();
    assert_eq!(tree.raws.len(), 1);
    assert!(!view.raw(&tree.raws[0]).unwrap().is_empty());
}
