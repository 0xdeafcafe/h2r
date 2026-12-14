use super::*;
use tags::defs::{default_record, encode};
use tags::repo::{Node, Region, TagSource};

fn graph() -> TagKey {
    TagKey::new(
        FourCC(*b"jmad"),
        r"halo3\objects\characters\masterchief\masterchief",
    )
}

fn text(label: &str) -> Val {
    Val::String(Str::Text(label.into()))
}

#[test]
fn multiplayer_riders_use_both_players_and_the_resolved_vehicle_lists() {
    let key = |group, name: &str| TagKey::new(FourCC(group), name);
    let globals = key(*b"matg", "globals");
    let scenario = key(*b"scnr", "level");
    let universal = key(*b"mulg", "multiplayer");
    let collection = key(*b"vehc", "collection");
    let spartan = key(*b"bipd", r"halo3\mp_player");
    // A retail Halo 2 player is a rider too.
    let elite = key(*b"bipd", r"objects\characters\elite\elite_mp");
    let placed = key(*b"vehi", "placed");
    let listed = key(*b"vehi", "listed");
    let spawned = key(*b"vehi", "spawned");
    let model = key(*b"hlmt", "hull");
    let turret = key(*b"vehi", "turret");
    let node = |fields| Node {
        fields,
        ..Default::default()
    };
    let mut reps = node(vec![
        (0xb4, Value::Ref(key(*b"bipd", r"halo3\campaign"))),
        (2 * 0xbc + 0xb4, Value::Ref(spartan.clone())),
        (3 * 0xbc + 0xb4, Value::Ref(elite.clone())),
    ]);
    reps.size = 0xbc;
    reps.count = 4;
    let mut tags = BTreeMap::from([
        (
            globals.clone(),
            vec![
                node(vec![
                    (0x138, Value::Block(1)),
                    (0x16c, Value::Ref(universal.clone())),
                ]),
                reps,
            ],
        ),
        (
            scenario.clone(),
            vec![node(vec![
                (4, Value::Ref(placed.clone())),
                (12, Value::Ref(collection.clone())),
            ])],
        ),
        (universal, vec![node(vec![(4, Value::Ref(listed.clone()))])]),
        (
            model.clone(),
            vec![node(vec![(4, Value::Ref(turret.clone()))])],
        ),
        (
            collection,
            vec![node(vec![
                (4, Value::Ref(spawned.clone())),
                (12, Value::Ref(placed.clone())),
            ])],
        ),
    ]);
    for (vehicle, name) in [
        (placed.clone(), "driver"),
        (listed, "pilot"),
        (turret, "gunner"),
        (spawned, "passenger"),
    ] {
        let mut seat = node(vec![
            (4, Value::String(name.into())),
            (8, Value::String("marker".into())),
        ]);
        seat.size = 0xb4;
        seat.count = 1;
        tags.insert(vehicle, vec![node(vec![(0x1c8, Value::Block(1))]), seat]);
    }
    tags.get_mut(&placed).unwrap()[0]
        .fields
        .insert(0, (0x38, Value::Ref(model)));
    let (players, vehicles) = multiplayer(&globals, &scenario, |key| {
        let nodes = tags.remove(key).expect("each resolved source read once");
        Ok(Some(LooseTag {
            key: key.clone(),
            body: Body::Tree(Tree {
                nodes,
                ..Default::default()
            }),
        }))
    })
    .unwrap();
    assert!(tags.is_empty());
    assert_eq!(players, BTreeSet::from([spartan, elite]));
    let labels: BTreeSet<String> = vehicles
        .values()
        .flatten()
        .map(|s| s.label.clone())
        .collect();
    assert_eq!(vehicles.len(), 4);
    assert_eq!(
        labels,
        BTreeSet::from([
            "driver".into(),
            "gunner".into(),
            "passenger".into(),
            "pilot".into()
        ])
    );
}

#[test]
#[ignore = "reads imported Halo 3 Guardian and vehicle maps under H2_TAGS"]
fn multiplayer_rider_recovers_warthog_entry_from_another_map() {
    let root = std::path::PathBuf::from(std::env::var_os("H2_TAGS").unwrap());
    let mut repo = TagRepo::open(&root).unwrap();
    let level = level_store::LevelEntry::read_in(Game::Halo3, &root, "guardian")
        .unwrap()
        .unwrap();
    let mut tag = level_store::View::new(&mut repo, &level.variants)
        .read(&graph())
        .unwrap()
        .unwrap();
    let def = def_of(tag.key.group).unwrap();
    let wanted = BTreeSet::from(["warthog_d".into(), "warthog_p".into(), "warthog_g".into()]);
    assert!(!labels(tag.tree().unwrap(), 0x34, 0).any(|s| s == "warthog_d"));
    complete(&root, &mut tag, wanted.clone()).unwrap();
    let build = decode(def, &tag).unwrap();
    for name in wanted {
        let mode = block(&build, "modes")
            .unwrap()
            .iter()
            .find(|r| r.get("name") == Some(&text(&name)))
            .unwrap_or_else(|| panic!("missing {name}"));
        let enters = block(mode, "classes")
            .unwrap()
            .iter()
            .flat_map(|class| block(class, "types").unwrap())
            .flat_map(|ty| block(ty, "actions").unwrap())
            .any(|a| {
                let Some(Val::Int(i)) = a.get("animation_index") else {
                    return false;
                };
                let Some(clip) = block(&build, "animations").unwrap().get(*i as usize) else {
                    return false;
                };
                a.get("name") == Some(&text("enter"))
                    && clip.get("name") == Some(&text(&format!("{name}:enter")))
            });
        assert!(enters, "{name} lacks a playable enter action");
    }
}

#[test]
fn campaign_rider_keeps_existing_slots_and_rebases_shared_and_cyclic_clips() {
    let def = def_of(graph().group).unwrap();
    let make = |path| default_record(def.child(path).unwrap());
    let mut dest = default_record(def);
    let mut source = default_record(def);
    let mut clip = make("animations");
    clip.set("static_pose", Val::Int(-1)).unwrap();
    clip.set("linked_animation_a", Val::Int(-1)).unwrap();
    clip.set("linked_animation_b", Val::Int(-1)).unwrap();
    clip.set("name", text("original")).unwrap();
    rows(&mut dest, "animations").unwrap().push(clip.clone());
    for (g, n) in [(&mut dest, "first"), (&mut source, "second")] {
        let mut screen = make("blend_screens");
        screen.set("name", text(n)).unwrap();
        rows(g, "blend_screens").unwrap().push(screen);
        let mut resource = make("data_resources");
        resource
            .set("load_flag", Val::Int(if n == "first" { 1 } else { 2 }))
            .unwrap();
        rows(g, "data_resources").unwrap().push(resource);
    }
    for (name, linked) in [("idle", 1), ("enter", 0), ("unused", -1)] {
        let mut a = clip.clone();
        a.set("name", text(name)).unwrap();
        a.set("linked_animation_b", Val::Int(linked)).unwrap();
        rows(&mut source, "animations").unwrap().push(a);
    }
    for label in ["driver", "other"] {
        let mut mode = make("modes");
        mode.set("name", text(label)).unwrap();
        let mut class = make("modes.classes");
        let mut ty = make("modes.classes.types");
        let mut action = make("modes.classes.types.actions");
        action.set("graph_index", Val::Int(-1)).unwrap();
        ty.set("actions", Val::Block(vec![action.clone(), action]))
            .unwrap();
        class.set("types", Val::Block(vec![ty])).unwrap();
        mode.set("classes", Val::Block(vec![class])).unwrap();
        rows(&mut source, "modes").unwrap().push(mode);
    }
    let mut wanted = BTreeSet::from(["driver".into()]);
    supplement(&mut dest, &source, &mut wanted).unwrap();
    assert!(wanted.is_empty());
    let tag = encode(def, graph(), &dest, Region::Metadata).unwrap();
    let reread = decode(def, &tag).unwrap();
    assert_eq!(block(&reread, "modes").unwrap().len(), 1);
    assert_eq!(block(&reread, "animations").unwrap().len(), 3);
    assert_eq!(reread.at("animations[0].name"), Some(&text("original")));
    for action in 0..2 {
        assert_eq!(
            reread.at(&format!(
                "modes[0].classes[0].types[0].actions[{action}].animation_index"
            )),
            Some(&Val::Int(1))
        );
    }
    assert_eq!(
        reread.at("animations[1].linked_animation_b"),
        Some(&Val::Int(2))
    );
    assert_eq!(
        reread.at("animations[2].linked_animation_b"),
        Some(&Val::Int(1))
    );
    assert_eq!(
        reread.at("animations[1].resource_index"),
        Some(&Val::Int(1))
    );
    assert_eq!(reread.bytes("animations[2].@0x12", 1), Some(vec![1]));
}

#[test]
#[ignore = "reads Sierra 117 and an installed Warthog graph under H2_TAGS"]
fn campaign_rider_can_drive_with_the_sierra_graph_and_retains_its_pelican_modes() {
    let root = std::path::PathBuf::from(std::env::var_os("H2_TAGS").unwrap());
    let mut repo = TagRepo::open(&root).unwrap();
    let level = level_store::LevelEntry::read_in(Game::Halo3, &root, "010_jungle")
        .unwrap()
        .unwrap();
    let mut tag = level_store::View::new(&mut repo, &level.variants)
        .read(&graph())
        .unwrap()
        .unwrap();
    let def = def_of(tag.key.group).unwrap();
    let old = decode(def, &tag).unwrap();
    complete(
        &root,
        &mut tag,
        BTreeSet::from(["warthog_d".into(), "warthog_p".into(), "warthog_g".into()]),
    )
    .unwrap();
    let build = decode(def, &tag).unwrap();
    let modes = block(&build, "modes").unwrap();
    let clips = block(&build, "animations").unwrap();
    for table in ["modes", "animations", "data_resources", "nodes"] {
        let before = block(&old, table).unwrap();
        assert_eq!(before, &block(&build, table).unwrap()[..before.len()]);
    }
    for label in [
        "warthog_d",
        "warthog_p",
        "warthog_g",
        "pelican_p_l05",
        "pelican_p_r05",
    ] {
        let mode = modes
            .iter()
            .find(|r| r.get("name") == Some(&text(label)))
            .unwrap_or_else(|| panic!("missing {label}"));
        let mut found = 0;
        for class in block(mode, "classes").unwrap() {
            for ty in block(class, "types").unwrap() {
                for action in block(ty, "actions").unwrap() {
                    let Some(Val::Int(i)) = action.get("animation_index") else {
                        panic!()
                    };
                    if *i < 0 {
                        continue;
                    }
                    let Some(Val::Int(index)) = clips[*i as usize].get("resource_index") else {
                        panic!()
                    };
                    let resource = &block(&build, "data_resources").unwrap()[*index as usize];
                    let Some(Val::Raw(tags::defs::RawVal::Res(raw))) = resource.get("data") else {
                        panic!()
                    };
                    assert!(repo.has_raw(raw), "{label} clip {i} resource {index}");
                    found += 1;
                }
            }
        }
        assert!(found > 0, "{label} has no playable actions");
    }
}

const DRIVER: u32 = 1 << 2;
const GUNNER: u32 = 1 << 3;
const PASSENGER: u32 = 0;

fn seat(label: &str, flags: u32) -> Seat {
    Seat {
        label: label.into(),
        flags,
    }
}

fn names(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|s| (*s).into()).collect()
}

/// The Warthog's seats, passenger before gunner so a kind, not an order,
/// picks the gunner's mode.
fn warthog() -> Vec<Seat> {
    vec![
        seat("warthog_d", DRIVER),
        seat("warthog_p", PASSENGER),
        seat("warthog_g", GUNNER),
    ]
}

#[test]
fn another_games_seats_share_the_riders_modes_of_the_same_kind() {
    let have = names(&["warthog_d", "warthog_p", "warthog_g"]);
    let donor = warthog();
    let mongoose = [seat("mongoose_d", DRIVER), seat("mongoose_p", PASSENGER)];
    let mut aliases = BTreeMap::new();
    let gaps = share(&have, &mongoose, &[vec![&donor[..]]], &mut aliases);
    assert!(gaps.is_empty());
    assert_eq!(
        aliases,
        BTreeMap::from([
            ("mongoose_d".into(), "warthog_d".into()),
            ("mongoose_p".into(), "warthog_p".into()),
        ])
    );
}

#[test]
fn a_gunner_seat_takes_a_gunner_mode_from_the_first_rung_that_has_one() {
    let have = names(&["warthog_d", "warthog_p", "warthog_g", "ghost_d"]);
    let ghost = [seat("ghost_d", DRIVER)];
    let donor = warthog();
    let troop = [seat("troop_g", GUNNER)];
    let mut aliases = BTreeMap::new();
    // The role donor (a Ghost) has no gunner: the next rung's Warthog does.
    let gaps = share(
        &have,
        &troop,
        &[vec![&ghost[..]], vec![&donor[..]]],
        &mut aliases,
    );
    assert!(gaps.is_empty());
    assert_eq!(aliases["troop_g"], "warthog_g");
}

#[test]
fn a_seat_with_no_mode_of_its_kind_is_a_gap_and_an_own_label_is_untouched() {
    let have = names(&["warthog_d"]);
    let donor = warthog();
    let seats = [
        seat("warthog_d", DRIVER),
        seat("mongoose_p", PASSENGER),
        seat("mongoose_p", PASSENGER),
    ];
    let mut aliases = BTreeMap::new();
    let gaps = share(&have, &seats, &[vec![&donor[..]]], &mut aliases);
    assert_eq!(gaps, vec!["mongoose_p".to_owned()]);
    assert!(aliases.is_empty());
}

#[test]
fn a_halo2_format_player_graph_takes_the_shared_seat_modes() {
    use tags::repo::TagFormat;
    let mut root = Node {
        bytes: vec![0; 0x38],
        count: 1,
        size: 0x38,
        fields: vec![(0x34, Value::Block(1))],
        ..Default::default()
    };
    root.bytes[0x34..0x38].copy_from_slice(&3u32.to_le_bytes());
    let modes_node = Node {
        bytes: vec![0; 3 * 0x14],
        count: 3,
        size: 0x14,
        align: 4,
        fields: vec![
            (0, Value::String("warthog_d".into())),
            (0x14, Value::String("warthog_p".into())),
            (0x28, Value::String("warthog_g".into())),
        ],
    };
    let mut tree = Tree {
        nodes: vec![root, modes_node],
        format: TagFormat::Halo2,
        ..Default::default()
    };
    let have = modes(&tree);
    let donor = warthog();
    let mut aliases = BTreeMap::new();
    let gaps = share(
        &have,
        &[seat("mongoose_d", DRIVER), seat("warthog_d", DRIVER)],
        &[vec![&donor[..]]],
        &mut aliases,
    );
    assert!(gaps.is_empty());
    super::super::seat_modes::add(&mut tree, &aliases).unwrap();
    assert_eq!(
        modes(&tree),
        names(&["warthog_d", "warthog_p", "warthog_g", "mongoose_d"])
    );
    assert_eq!(tree.nodes[1].count, 4);
    assert_eq!(&tree.nodes[0].bytes[0x34..0x38], &4u32.to_le_bytes());
}

#[test]
fn a_vehicles_seats_carry_their_flags() {
    let mut seats = Node {
        bytes: vec![0; 2 * 0xb4],
        count: 2,
        size: 0xb4,
        fields: vec![
            (4, Value::String("mongoose_d".into())),
            (0xb4 + 4, Value::String("mongoose_p".into())),
        ],
        ..Default::default()
    };
    seats.bytes[0..4].copy_from_slice(&DRIVER.to_le_bytes());
    let tree = Tree {
        nodes: vec![
            Node {
                fields: vec![(0x1c8, Value::Block(1))],
                ..Default::default()
            },
            seats,
        ],
        ..Default::default()
    };
    assert_eq!(
        seat_rows(&tree),
        vec![seat("mongoose_d", DRIVER), seat("mongoose_p", PASSENGER)]
    );
    assert_eq!(seat_rows(&tree)[0].kind(), SeatKind::Driver);
}
