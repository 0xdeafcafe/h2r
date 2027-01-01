use super::*;
use h1_store::key::Game;
use h3_map::tag::{TagMemory, read_root};

struct Memory(Vec<u8>);

impl TagMemory for Memory {
    fn read_addr(&mut self, addr: u32, len: usize) -> h3_map::Result<Vec<u8>> {
        let start = addr as usize;
        self.0
            .get(start..start + len)
            .map(|x| x.to_vec())
            .ok_or_else(|| h3_map::Error::Invalid("test field out of bounds".into()))
    }
}

fn source(actor: u16, body: f32) -> Struct {
    let mut bytes = vec![0; 0x300];
    for (at, addr) in [(0x6c, 0x200_u32), (0x78, 0x240)] {
        bytes[at..at + 4].copy_from_slice(&1_u32.to_be_bytes());
        bytes[at + 4..at + 8].copy_from_slice(&addr.to_be_bytes());
    }
    bytes[0x200..0x204].copy_from_slice(&0x284_u32.to_be_bytes());
    bytes[0x204..0x206].copy_from_slice(&actor.to_be_bytes());
    bytes[0x214..0x218].copy_from_slice(&4_f32.to_be_bytes());
    bytes[0x244..0x248].copy_from_slice(&body.to_be_bytes());
    bytes[0x294..0x298].copy_from_slice(&2_f32.to_be_bytes());
    bytes[0x298..0x29c].copy_from_slice(&3_f32.to_be_bytes());
    let def = h3_map::def::group(FourCc::new("char").unwrap()).unwrap();
    read_root(&mut Memory(bytes), TagId::new(0, 1), 0, def).unwrap().root
}

#[test]
fn perception_preserves_state_timings_and_moves_the_source_surprise_distance() {
    let mut bytes = vec![0; 0x240];
    bytes[0x90..0x94].copy_from_slice(&1_u32.to_be_bytes());
    bytes[0x94..0x98].copy_from_slice(&0x200_u32.to_be_bytes());
    bytes[0x224..0x228].copy_from_slice(&7_f32.to_be_bytes());
    bytes[0x228..0x22c].copy_from_slice(&23_f32.to_be_bytes());
    let def = h3_map::def::group(FourCc::new("char").unwrap()).unwrap();
    let src = read_root(&mut Memory(bytes), TagId::new(0, 1), 0, def).unwrap().root;
    let dest = Defs::builtin().group(CHAR).unwrap().child("perception").unwrap();
    let timings = [("combat_perception_time", 1.), ("guard_perception_time", 2.), ("non_combat_perception_time", 3.)];
    let mut row = defs::default_record(dest);
    for (name, t) in timings {
        set(&mut row, name, Val::Float(t)).unwrap();
    }
    let template = Val::Block(vec![row]);
    let out = properties(&src, dest, "perception", Some(&template), &mut Vec::new()).unwrap();
    for (name, t) in timings {
        assert_eq!(out[0].at(name), Some(&Val::Float(t)));
    }
    assert_eq!(out[0].at("first_acknowledge_surprise_distance"), Some(&Val::Float(23.)));
}

#[test]
fn properties_translate_the_source_offsets_and_leave_empty_blocks_inherited() {
    let h2 = Defs::builtin().group(CHAR).unwrap();
    let src = source(7, 123.0);
    let mut lost = Vec::new();
    let general = properties(&src, h2.child("general").unwrap(), "general", None, &mut lost).unwrap();
    assert_eq!(general[0].at("flags"), Some(&Val::Int(4)));
    assert_eq!(general[0].at("actor_type"), Some(&Val::Int(7)));
    assert_eq!(general[0].at("scariness"), Some(&Val::Float(4.0)));
    assert!(lost.iter().any(|s| s.contains("0x280")));
    let vitality = properties(&src, h2.child("vitality").unwrap(), "vitality", None, &mut lost).unwrap();
    assert_eq!(vitality[0].at("body"), Some(&Val::Float(123.0)));
    assert_eq!(vitality[0].at("stun_time_bounds"), Some(&Val::floats(&[2.0, 3.0])));
    assert!(
        properties(&src, h2.child("look").unwrap(), "look", None, &mut lost)
            .unwrap()
            .is_empty()
    );
    // The three pure forms are of the Flood, and no type past them is known.
    for form in 20..=22 {
        let general = properties(&source(form, 1.0), h2.child("general").unwrap(), "general", None, &mut lost).unwrap();
        assert_eq!(general[0].at("actor_type"), Some(&Val::Int(9)));
    }
    let bad = source(23, f32::NAN);
    for field in ["general", "vitality"] {
        assert!(properties(&bad, h2.child(field).unwrap(), field, None, &mut lost).is_err());
    }
}

fn style_template(k: &TagKey) -> std::result::Result<LooseTag, String> {
    let d = Defs::builtin().group(CHAR).unwrap();
    let mut r = defs::default_record(d);
    link(&mut r, "style", Some(TagKey::new(FourCC(*b"styl"), r"ai\all"))).unwrap();
    link(&mut r, "major", Some(TagKey::new(CHAR, "stale"))).unwrap();
    defs::encode(d, k.clone(), &r, Region::Metadata).map_err(|e| e.to_string())
}

#[test]
fn template_must_be_the_exact_exported_halo_two_character() {
    let d = Defs::builtin().group(CHAR).unwrap();
    let k = TagKey::new(CHAR, MARINE);
    let mut t = style_template(&k).unwrap();
    assert!(template(&k, &t, d).is_ok());
    assert!(template(&TagKey::new(CHAR, ELITE), &t, d).is_err());
    let Body::Tree(tree) = &mut t.body else { unreachable!() };
    tree.format = TagFormat::Halo3;
    assert!(template(&k, &t, d).is_err());
}

#[test]
#[ignore = "reads Sierra 117 from the owner's Halo 3 disc ($H3_ISO)"]
fn disc_sierra_characters() {
    let file = std::fs::File::open(crate::tests::iso_path().expect("set H3_ISO")).unwrap();
    let mut map = h3_map::disc::open_map(std::io::BufReader::new(file), "maps/010_jungle.map").unwrap();
    let prefix = Game::Halo3.prefix();
    let mut units = BTreeSet::new();
    for &(path, _, _) in ROLES {
        let source = map.find_tag(path, FourCc::new("char").unwrap()).unwrap();
        let tag = map.read_typed(source).unwrap();
        for segment in tag.segments().unwrap() {
            assert_eq!(
                map.read_tag_addr(segment.addr, segment.bytes.len()).unwrap(),
                segment.bytes
            );
        }
        if let Some((_, unit)) = reference(&map, &tag.root, "unit", "bipd").unwrap() {
            units.insert(key(prefix, BIPD, unit));
        }
    }
    assert_eq!(units.len(), 4);
    assert!(
        sierra(&mut map, prefix, &BTreeSet::new(), &mut style_template)
            .unwrap_err()
            .to_string()
            .contains("missing converted unit")
    );
    let output = sierra(&mut map, prefix, &units, &mut style_template).unwrap();
    assert_eq!(output.tags.len(), 8);
    let get = |path| {
        let t = output.tags.iter().find(|t| t.key == key(prefix, CHAR, path)).unwrap();
        assert!(matches!(&t.body, Body::Tree(tree) if tree.format == TagFormat::Halo3));
        defs::decode(Defs::builtin().group(CHAR).unwrap(), t).unwrap()
    };
    let marine = get(MARINE);
    assert_eq!(marine.at("variants[0].variant_name"), Some(&Val::text("ma1")));
    assert_eq!(marine.at("variants[0].variant_index"), Some(&Val::Int(14)));
    assert_eq!(marine.at("vitality[0].body"), Some(&Val::Float(150.0)));
    let dervish = get(r"objects\characters\dervish\ai\dervish");
    assert_eq!(dervish.at("vitality[0].shield"), Some(&Val::Float(160.0)));
    assert!(
        matches!(dervish.at("unit"), Some(Val::Ref { target: Target::Key(k), .. }) if *k == key(prefix, BIPD, r"objects\characters\dervish\dervish_ai"))
    );
    assert!(
        matches!(get(ELITE).at("major"), Some(Val::Ref { target: Target::Key(k), .. }) if *k == key(prefix, CHAR, MAJOR))
    );
    assert!(matches!(
        get(MAJOR).at("major"),
        Some(Val::Ref {
            target: Target::Null,
            ..
        })
    ));
    assert!(
        matches!(get(MAJOR).at("parent"), Some(Val::Ref { target: Target::Key(k), .. }) if *k == key(prefix, CHAR, ELITE))
    );
    assert!(output.losses.iter().any(|(_, l)| l.contains("auto-resurrection")));
}

#[test]
#[ignore = "reads The Ark characters from $H3_ISO"]
fn disc_ark_bowl_characters() {
    let file = std::fs::File::open(crate::tests::iso_path().expect("set H3_ISO")).unwrap();
    let mut map = h3_map::disc::open_map(std::io::BufReader::new(file), "maps/070_waste.map").unwrap();
    let prefix = Game::Halo3.prefix();
    let mut units: BTreeSet<_> = crate::characters::JUNGLE_ACTORS.into_iter()
        .map(|actor| key(prefix, BIPD, actor.biped())).collect();
    assert!(ark_bowl(&mut map, prefix, &units, &mut style_template).is_err());
    units.insert(key(prefix, BIPD, crate::characters::JACKAL_ACTOR.biped()));
    let output = ark_bowl(&mut map, prefix, &units, &mut style_template).unwrap();
    assert_eq!(output.tags.len(), 15);
    units.insert(key(prefix, BIPD, crate::characters::HUNTER_ACTOR.biped()));
    let output = ark_bowl(&mut map, prefix, &units, &mut style_template).unwrap();
    assert_eq!(output.tags.len(), 16);
    for path in [GRUNT, HEAVY, BRUTE, CAPTAIN, JACKAL, JACKAL_SNIPER, PHANTOM_PILOT, HUNTER] {
        assert!(output.tags.iter().any(|t| t.key == key(prefix, CHAR, path)));
    }
}

#[test]
fn encounter_character_sets_have_no_external_parent_or_promotion() {
    for roles in [ROLES, JUNGLE_ROLES, WORKERTOWN_ROLES, WORKERTOWN_MARINES, WORKERTOWN_SWARM] {
        let paths: BTreeSet<_> = roles.iter().map(|r| r.0).collect();
        assert_eq!(paths.len(), roles.len());
        for &(path, parent, major) in roles {
            for target in [parent, major].into_iter().flatten() {
                assert!(paths.contains(target), "{path} requires {target}");
            }
        }
    }
}

#[test]
#[ignore = "reads Sierra 117 from the owner's Halo 3 disc ($H3_ISO)"]
fn disc_sierra_jungle_walk_characters() {
    let file = std::fs::File::open(crate::tests::iso_path().expect("set H3_ISO")).unwrap();
    let mut map = h3_map::disc::open_map(std::io::BufReader::new(file), "maps/010_jungle.map").unwrap();
    let prefix = Game::Halo3.prefix();
    let mut units: BTreeSet<_> = crate::characters::JUNGLE_ACTORS
        .into_iter()
        .map(|actor| key(prefix, BIPD, actor.biped()))
        .collect();
    let output = jungle_walk(&mut map, prefix, &units, &mut |k| {
        assert!(matches!(k.path.as_str(), GENERIC | GRUNT | GRUNT_MAJOR | GRUNT_ULTRA | HEAVY
            | BRUTE | BRUTE_MAJOR | CAPTAIN));
        style_template(k)
    }).unwrap();
    assert_eq!(output.tags.len(), 12);
    let get = |path| {
        let tag = output.tags.iter().find(|t| t.key == key(prefix, CHAR, path)).unwrap();
        defs::decode(Defs::builtin().group(CHAR).unwrap(), tag).unwrap()
    };
    assert_eq!(get(HEAVY).at("variants[0].variant_index"), Some(&Val::Int(4)));
    assert_eq!(get(GRUNT).at("vitality[0].body"), Some(&Val::Float(25.0)));
    let captain = get(CAPTAIN_MAJOR);
    assert_eq!(captain.at("vitality[0].shield"), Some(&Val::Float(79.0)));
    assert!(matches!(captain.at("major"),
        Some(Val::Ref { target: Target::Key(k), .. }) if *k == key(prefix, CHAR, CAPTAIN_ULTRA)));
    let role = get(NO_GRENADE);
    assert_eq!(role.at("variants[0].variant_index"), Some(&Val::Int(11)));
    assert!(matches!(role.at("parent"),
        Some(Val::Ref { target: Target::Key(k), .. }) if *k == key(prefix, CHAR, CAPTAIN_MAJOR)));
    assert!(matches!(role.at("vitality"), Some(Val::Block(rows)) if rows.is_empty()));
    assert!(output.losses.iter().any(|(k, loss)| {
        *k == key(prefix, CHAR, NO_GRENADE) && loss.contains("grenade restriction")
    }));
    assert!(grunt_camp(&mut map, prefix, &units, &mut style_template).is_err());
    let jackal = crate::characters::JACKAL_ACTOR;
    units.insert(key(prefix, BIPD, jackal.biped()));
    let camp = grunt_camp(&mut map, prefix, &units, &mut style_template).unwrap();
    assert_eq!(camp.tags.len(), 16);
    let role = |path| {
        let tag = camp.tags.iter().find(|t| t.key == key(prefix, CHAR, path)).unwrap();
        defs::decode(Defs::builtin().group(CHAR).unwrap(), tag).unwrap()
    };
    assert!(matches!(role(CAMP_CAPTAIN).at("major"),
        Some(Val::Ref { target: Target::Key(k), .. }) if *k == key(prefix, CHAR, NO_GRENADE)));
    assert_eq!(role(JACKAL_SNIPER).at("variants[0].variant_index"), Some(&Val::Int(2)));
    units.remove(&key(prefix, BIPD, r"objects\characters\brute\brute"));
    let error = jungle_walk(&mut map, prefix, &units, &mut style_template).unwrap_err();
    assert!(error.to_string().contains("missing converted unit"));
}

#[test]
#[ignore = "reads Floodgate from the Halo 3 disc ($H3_ISO)"]
fn disc_workertown_characters() {
    let file = std::fs::File::open(crate::tests::iso_path().expect("set H3_ISO")).unwrap();
    let mut map = h3_map::disc::open_map(std::io::BufReader::new(file), "maps/050_floodvoi.map").unwrap();
    let prefix = Game::Halo3.prefix();
    let mut units: BTreeSet<_> = crate::characters::WORKERTOWN_ACTORS
        .into_iter()
        .map(|actor| key(prefix, BIPD, actor.biped()))
        .collect();
    assert_eq!(units.len(), 5);
    let mut templates = Vec::new();
    let output = workertown(&mut map, prefix, &units, &mut |k| {
        templates.push(k.path.clone());
        style_template(k)
    }).unwrap();
    assert_eq!(templates, [GENERIC, MARINE, ELITE, MAJOR, DERVISH, H2_FLOOD_ELITE, FLOOD_HUMAN, H2_FLOOD_ELITE]);
    assert_eq!(output.tags.len(), 8);
    let get = |path| {
        let tag = output.tags.iter().find(|t| t.key == key(prefix, CHAR, path)).unwrap();
        defs::decode(Defs::builtin().group(CHAR).unwrap(), tag).unwrap()
    };
    let base = get(FLOOD_BASE);
    assert!(matches!(base.at("unit"), Some(Val::Ref { target: Target::Null, .. })));
    assert_eq!(base.at("general[0].actor_type"), Some(&Val::Int(9)));
    assert_eq!(base.at("vitality[0].body"), Some(&Val::Float(40.0)));
    assert_eq!(base.at("variants[0].variant_index"), Some(&Val::Int(-1)));
    for (role, unit, variant) in [
        (FLOOD_HUMAN, r"objects\characters\floodcombat_human\floodcombat_human", "standard_fch"),
        (FLOOD_BRUTE, r"objects\characters\floodcombat_brute\floodcombat_brute", "default"),
    ] {
        let actor = get(role);
        assert!(matches!(actor.at("parent"),
            Some(Val::Ref { target: Target::Key(k), .. }) if *k == key(prefix, CHAR, FLOOD_BASE)));
        assert!(matches!(actor.at("unit"),
            Some(Val::Ref { target: Target::Key(k), .. }) if *k == key(prefix, BIPD, unit)));
        assert!(matches!(actor.at("vitality"), Some(Val::Block(rows)) if rows.is_empty()));
        assert_eq!(actor.at("variants[0].variant_name"), Some(&Val::text(variant)));
        assert_eq!(actor.at("variants[0].variant_index"), Some(&Val::Int(0)));
    }
    assert!(output.losses.iter().any(|(k, why)| *k == key(prefix, CHAR, FLOOD_BRUTE)
        && why.contains(H2_FLOOD_ELITE)));
    units.remove(&key(prefix, BIPD, r"objects\characters\floodcombat_brute\floodcombat_brute"));
    let error = workertown(&mut map, prefix, &units, &mut style_template).unwrap_err();
    assert!(error.to_string().contains("missing converted unit"));
}

#[test]
#[ignore = "reads Floodgate from the Halo 3 disc ($H3_ISO)"]
fn disc_workertown_reinforcements_and_infection_use_independent_units() {
    let file = std::fs::File::open(crate::tests::iso_path().expect("set H3_ISO")).unwrap();
    let mut map = h3_map::disc::open_map(std::io::BufReader::new(file), "maps/050_floodvoi.map").unwrap();
    let prefix = Game::Halo3.prefix();
    let mut units = BTreeSet::from([key(prefix, BIPD, r"objects\characters\marine\marine")]);
    assert!(workertown_reinforcements(&mut map, prefix, &units, &mut style_template).is_err());
    units.insert(key(prefix, BIPD, r"objects\characters\marine\marine_female\marine_female"));
    let marines = workertown_reinforcements(&mut map, prefix, &units, &mut style_template).unwrap();
    assert_eq!(marines.tags.len(), 4);
    for path in [MARINE_SGT, MARINE_FEMALE] {
        assert!(marines.tags.iter().any(|tag| tag.key == key(prefix, CHAR, path)));
    }
    let path = r"objects\characters\flood_infection\flood_infection";
    let mut units = BTreeSet::from([key(prefix, BIPD, path)]);
    assert!(workertown_infection(&mut map, prefix, &units, &mut style_template).is_err());
    let creature = key(prefix, CREA, path);
    units.insert(creature.clone());
    let swarm = workertown_infection(&mut map, prefix, &units, &mut style_template).unwrap();
    assert_eq!(swarm.tags.len(), 2);
    let tag = swarm.tags.iter().find(|tag| tag.key == key(prefix, CHAR, INFECTION)).unwrap();
    let root = defs::decode(Defs::builtin().group(CHAR).unwrap(), tag).unwrap();
    assert!(matches!(root.at("unit"), Some(Val::Ref { target: Target::Null, .. })));
    assert!(matches!(root.at("creature"), Some(Val::Ref { target: Target::Key(k), .. }) if *k == creature));
    assert_eq!(root.at("general[0].actor_type"), Some(&Val::Int(10)));
}


#[test]
#[ignore = "reads the summit characters from Halo ($H3_ISO)"]
fn disc_summit_characters() {
    let file = std::fs::File::open(crate::tests::iso_path().expect("set H3_ISO")).unwrap();
    let mut map = h3_map::disc::open_map(std::io::BufReader::new(file), "maps/120_halo.map").unwrap();
    let prefix = Game::Halo3.prefix();
    let mut units: BTreeSet<_> = crate::characters::SUMMIT_ACTORS
        .into_iter().map(|actor| key(prefix, BIPD, actor.biped())).collect();
    let output = summit(&mut map, prefix, &units, &mut style_template).unwrap();
    assert_eq!(output.tags.len(), 8);
    let get = |path| {
        let tag = output.tags.iter().find(|t| t.key == key(prefix, CHAR, path)).unwrap();
        defs::decode(Defs::builtin().group(CHAR).unwrap(), tag).unwrap()
    };
    assert_eq!(get(PURE_BASE).at("general[0].actor_type"), Some(&Val::Int(9)));
    assert_eq!(get(STALKER).at("general[0].actor_type"), Some(&Val::Int(9)));
    assert!(matches!(get(PURE_BASE).at("unit"), Some(Val::Ref { target: Target::Null, .. })));
    assert!(matches!(get(H2_FLOOD_ELITE).at("major"),
        Some(Val::Ref { target: Target::Key(k), .. }) if *k == key(prefix, CHAR, FLOOD_SHIELDED)));
    let actor = key(prefix, BIPD, r"objects\characters\flood_stalker\flood_stalker");
    assert!(matches!(get(STALKER).at("unit"),
        Some(Val::Ref { target: Target::Key(k), .. }) if *k == actor));
    assert!(units.remove(&actor));
    assert!(summit(&mut map, prefix, &units, &mut style_template).is_err());
}

#[test]
#[ignore = "reads Halo's control-room characters from the supplied Halo 3 disc"]
fn disc_control_room_characters() {
    let file = std::fs::File::open(crate::tests::iso_path().expect("set H3_ISO")).unwrap();
    let mut map = h3_map::disc::open_map(std::io::BufReader::new(file), "maps/120_halo.map").unwrap();
    let prefix = Game::Halo3.prefix();
    let mut units: BTreeSet<_> = crate::characters::CONTROL_ROOM_ACTORS
        .into_iter().map(|actor| key(prefix, BIPD, actor.biped())).collect();
    let output = control_room(&mut map, prefix, &units, &mut |k| {
        assert_ne!(k.path, JOHNSON_BOSS);
        assert_ne!(k.path, MONITOR_COMBAT);
        style_template(k)
    }).unwrap();
    assert_eq!(output.tags.len(), 9);
    let get = |path| {
        let tag = output.tags.iter().find(|t| t.key == key(prefix, CHAR, path)).unwrap();
        defs::decode(Defs::builtin().group(CHAR).unwrap(), tag).unwrap()
    };
    let johnson = get(JOHNSON_BOSS);
    assert_eq!(johnson.at("variants[0].variant_name"), Some(&Val::text("johnson_dead")));
    assert_eq!(johnson.at("variants[0].variant_index"), Some(&Val::Int(35)));
    assert!(matches!(johnson.at("parent"),
        Some(Val::Ref { target: Target::Key(k), .. }) if *k == key(prefix, CHAR, JOHNSON)));
    assert!(matches!(johnson.at("unit"),
        Some(Val::Ref { target: Target::Key(k), .. }) if *k == key(prefix, BIPD, crate::characters::JOHNSON_BOSS_BIPED)));
    assert!(matches!(johnson.at("vitality"), Some(Val::Block(rows)) if rows.is_empty()));
    assert_eq!(get(JOHNSON).at("vitality[0].body"), Some(&Val::Float(200.0)));
    let combat = get(MONITOR_COMBAT);
    assert_eq!(combat.at("variants[0].variant_name"), Some(&Val::text("monitor_combat")));
    assert_eq!(combat.at("variants[0].variant_index"), Some(&Val::Int(1)));
    assert!(matches!(combat.at("parent"),
        Some(Val::Ref { target: Target::Key(k), .. }) if *k == key(prefix, CHAR, MONITOR)));
    assert_eq!(get(DERVISH).at("variants[0].variant_name"), Some(&Val::text("default_arb")));
    let monitor = get(MONITOR);
    assert_eq!(monitor.at("general[0].actor_type"), Some(&Val::Int(12)));
    assert_eq!(monitor.at("vitality[0].body"), Some(&Val::Float(2000.0)));
    assert_eq!(monitor.at("vitality[0].shield"), Some(&Val::Float(20.0)));
    assert!(matches!(monitor.at("unit"),
        Some(Val::Ref { target: Target::Key(k), .. }) if *k == key(prefix, BIPD, crate::characters::MONITOR_BIPED)));
    for actor in crate::characters::CONTROL_ROOM_ACTORS {
        let unit = key(prefix, BIPD, actor.biped());
        assert!(units.remove(&unit));
        assert!(control_room(&mut map, prefix, &units, &mut style_template).is_err());
        units.insert(unit);
    }
}

#[test]
#[ignore = "reads the carrier and lakebed cast from Floodgate ($H3_ISO)"]
fn disc_floodgate_carrier_and_lakebed() {
    let file = std::fs::File::open(crate::tests::iso_path().expect("set H3_ISO")).unwrap();
    let mut map = h3_map::disc::open_map(std::io::BufReader::new(file), "maps/050_floodvoi.map").unwrap();
    let prefix = Game::Halo3.prefix();
    let mut units: BTreeSet<_> = crate::characters::WORKERTOWN_ACTORS.into_iter()
        .chain(crate::characters::FLOODGATE_ACTORS)
        .map(|actor| key(prefix, BIPD, actor.biped())).collect();
    let carrier = warehouse_carrier(&mut map, prefix, &units, &mut style_template).unwrap();
    let tag = carrier.tags.iter().find(|t| t.key == key(prefix, CHAR, CARRIER)).unwrap();
    let root = defs::decode(Defs::builtin().group(CHAR).unwrap(), tag).unwrap();
    let unit = key(prefix, BIPD, r"objects\characters\floodcarrier\floodcarrier");
    assert_eq!(root.at("general[0].actor_type"), Some(&Val::Int(11)));
    assert!(matches!(root.at("unit"), Some(Val::Ref { target: Target::Key(k), .. }) if *k == unit));
    assert!(units.remove(&unit));
    assert!(warehouse_carrier(&mut map, prefix, &units, &mut style_template).is_err());
    let graph = lakebed(&mut map, prefix, &units, &mut style_template).unwrap();
    assert_eq!(graph.tags.len(), 8);
    for path in [STALKER, PURE_BASE, H2_FLOOD_ELITE, FLOOD_SHIELDED] {
        assert!(graph.tags.iter().any(|tag| tag.key == key(prefix, CHAR, path)));
    }
}

#[test]
#[ignore = "reads The Covenant's Hornet pilots from the supplied Halo 3 disc"]
fn disc_covenant_hornet_pilot_keeps_its_variant_and_parent() {
    let file = std::fs::File::open(crate::tests::iso_path().expect("set H3_ISO")).unwrap();
    let mut map = h3_map::disc::open_map(std::io::BufReader::new(file), "maps/100_citadel.map").unwrap();
    let prefix = Game::Halo3.prefix();
    let mut units: BTreeSet<_> = crate::characters::TOWER_ACTORS
        .into_iter().map(|actor| key(prefix, BIPD, actor.biped())).collect();
    assert!(tower(&mut map, prefix, &units, &mut style_template).is_err());
    let infection = key(prefix, CREA, r"objects\characters\flood_infection\flood_infection");
    units.insert(infection.clone());
    let output = tower(&mut map, prefix, &units, &mut |k| {
        assert_ne!(k.path, MARINE_PILOT);
        style_template(k)
    }).unwrap();
    assert_eq!(output.tags.len(), 22);
    let carrier = output.tags.iter().find(|t| t.key == key(prefix, CHAR, CARRIER)).unwrap();
    let carrier = defs::decode(Defs::builtin().group(CHAR).unwrap(), carrier).unwrap();
    let carrier_unit = key(prefix, BIPD, r"objects\characters\floodcarrier\floodcarrier");
    assert!(matches!(carrier.at("unit"), Some(Val::Ref { target: Target::Key(k), .. }) if *k == carrier_unit));
    let swarm = output.tags.iter().find(|t| t.key == key(prefix, CHAR, INFECTION)).unwrap();
    let swarm = defs::decode(Defs::builtin().group(CHAR).unwrap(), swarm).unwrap();
    assert!(matches!(swarm.at("creature"), Some(Val::Ref { target: Target::Key(k), .. }) if *k == infection));
    let stalker = output.tags.iter().find(|t| t.key == key(prefix, CHAR, BRUTE_STALKER)).unwrap();
    let stalker = defs::decode(Defs::builtin().group(CHAR).unwrap(), stalker).unwrap();
    assert_eq!(stalker.at("variants[0].variant_index"), Some(&Val::Int(3)));
    assert_eq!(stalker.at("variants[0].variant_name"), Some(&Val::text("stalker")));
    assert!(matches!(stalker.at("parent"),
        Some(Val::Ref { target: Target::Key(k), .. }) if *k == key(prefix, CHAR, BRUTE)));
    let chief = output.tags.iter().find(|t| t.key == key(prefix, CHAR, CHIEF_WEAPON)).unwrap();
    let chief = defs::decode(Defs::builtin().group(CHAR).unwrap(), chief).unwrap();
    assert_eq!(chief.at("variants[0].variant_index"), Some(&Val::Int(5)));
    assert_eq!(chief.at("variants[0].variant_name"), Some(&Val::text("chieftain_weapon")));
    let tag = output.tags.iter().find(|t| t.key == key(prefix, CHAR, MARINE_PILOT)).unwrap();
    let pilot = defs::decode(Defs::builtin().group(CHAR).unwrap(), tag).unwrap();
    assert_eq!(pilot.at("variants[0].variant_name"), Some(&Val::text("pilot")));
    assert_eq!(pilot.at("variants[0].variant_index"), Some(&Val::Int(2)));
    assert!(matches!(pilot.at("parent"),
        Some(Val::Ref { target: Target::Key(k), .. }) if *k == key(prefix, CHAR, MARINE)));
    let unit = key(prefix, BIPD, r"objects\characters\marine\marine");
    assert!(matches!(pilot.at("unit"),
        Some(Val::Ref { target: Target::Key(k), .. }) if *k == unit));
    assert!(units.remove(&unit));
    assert!(tower(&mut map, prefix, &units, &mut style_template).is_err());
}

#[test]
#[ignore = "reads Crow's Nest characters from $H3_ISO"]
fn disc_hangar_characters() {
    let file = std::fs::File::open(crate::tests::iso_path().expect("set H3_ISO")).unwrap();
    let mut map = h3_map::disc::open_map(std::io::BufReader::new(file), "maps/020_base.map").unwrap();
    let prefix = Game::Halo3.prefix();
    let mut units: BTreeSet<_> = crate::characters::JUNGLE_ACTORS.into_iter()
        .map(|actor| key(prefix, BIPD, actor.biped())).collect();
    assert!(hangar(&mut map, prefix, &units, &mut style_template).is_err());
    units.insert(key(prefix, BIPD, crate::characters::JACKAL_ACTOR.biped()));
    let output = hangar(&mut map, prefix, &units, &mut style_template).unwrap();
    assert_eq!(output.tags.len(), 12);
    for path in [BRUTE, BRUTE_MAJOR, GRUNT, JACKAL, CAPTAIN, CAPTAIN_MAJOR, CAPTAIN_ULTRA] {
        assert!(output.tags.iter().any(|t| t.key == key(prefix, CHAR, path)));
    }
    assert!(!output.tags.iter().any(|t| t.key == key(prefix, CHAR, PHANTOM_PILOT)));
}

#[test]
fn every_number_a_vehicle_is_driven_by_has_its_place_in_halo_3s_row() {
    let mut bytes = vec![0; 0x300];
    bytes[0x198..0x19c].copy_from_slice(&1_u32.to_be_bytes());
    bytes[0x19c..0x1a0].copy_from_slice(&0x200_u32.to_be_bytes());
    // The Warthog's: the radius first, the steepest turn and its top speed.
    for (at, v) in [(0x24, 1_f32), (0x40, 60.), (0x68, 1.), (0x80, 6.), (0x88, 0.349)] {
        bytes[0x200 + at..0x204 + at].copy_from_slice(&v.to_be_bytes());
    }
    bytes[0x2c8..0x2ca].copy_from_slice(&3_u16.to_be_bytes());
    let def = h3_map::def::group(FourCc::new("char").unwrap()).unwrap();
    let src = read_root(&mut Memory(bytes), TagId::new(0, 1), 0, def).unwrap().root;
    let row = &block(&src, "vehicles").unwrap()[0];
    let def = Defs::builtin().group(CHAR).unwrap().child("vehicles").unwrap();
    let mut out = defs::default_record(def);
    drive_by(&mut out, row, def).unwrap();
    let float = |name: &str| match out.at(name) {
        Some(Val::Float(x)) => *x,
        other => panic!("{name}: {other:?}"),
    };
    assert_eq!(float("ai_pathfinding_radius"), 1.);
    assert_eq!(float("ai_maximum_steering_angle"), 60.);
    assert_eq!(float("ai_throttle_maximum"), 1.);
    assert_eq!(float("theoretical_maximum_speed"), 6.);
    assert_eq!(float("ai_allowable_aim_deviation_angle"), 0.349);
    assert_eq!(out.at("obstacle_ignore_size"), Some(&Val::Enum(3)));
}
