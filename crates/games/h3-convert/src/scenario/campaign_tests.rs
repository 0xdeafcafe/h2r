use super::*;
use h3_map::campaign::{self as source, PlayerStart};
use tags::repo::{Body, Value as Stored};

fn child(b: &Block, at: u32) -> (u32, &Block) {
    b.fixups
        .iter()
        .find_map(|f| match &f.kind {
            FixupKind::Block { count, child } if f.offset == at => Some((*count, child)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing block {at:#x}"))
}

fn half(b: &Block, offset: usize) -> u16 {
    u16::from_le_bytes(b.bytes[offset..offset + 2].try_into().unwrap())
}

fn word(b: &Block, offset: usize) -> u32 {
    u32::from_le_bytes(b.bytes[offset..offset + 4].try_into().unwrap())
}

fn opening() -> Opening {
    Opening {
        zone_index: 4,
        members: [1, 3]
            .into_iter()
            .map(|bsp_index| ZoneMember {
                bsp_index,
                bsp: h3_map::TagId::new(bsp_index as u16, 1),
                lighting: h3_map::TagId::new(9, 1),
                lightmap_row: 3 - bsp_index,
            })
            .collect(),
        starts: std::array::from_fn(|i| PlayerStart {
            player_type: [0, 1, 4, 4][i],
            bsp_index: 3,
            flag_index: i,
            position: [i as f32, 1.25, 2.0],
            facing: [-0.75, 0.125],
        }),
        solo_profile: 0,
        coop_profile: 1,
        script_pitch: -11,
    }
}

#[test]
fn starts_keep_pitch_and_remap_section_without_mp_fields() {
    let mut root = fresh_root();
    let mut opening = opening();
    let sections = Sections {
        members: &opening.members,
        composed: false,
    };
    write_starts(&mut root, &opening, sections).unwrap();
    let (n, starts) = child(&root, 0x100);
    assert_eq!(n, 4);
    let (count, scripting) = child(&root, SCRIPTING_DATA);
    assert_eq!((count, scripting.bytes.len()), (1, 0x80));
    let points = child(child(scripting, 0).1, 0x20).1;
    for (i, start) in opening.starts.iter().enumerate() {
        let at = i * 0x34;
        assert_eq!(word(starts, at), start.position[0].to_bits());
        assert_eq!(word(starts, at + 0xc), start.facing[0].to_bits());
        assert_eq!(half(starts, at + 0x12), 1);
        assert_eq!(half(starts, at + 0x2c), start.player_type);
        // The typed co-op binding: seat 0 the co-op profile row, the rest none.
        let bound = half(starts, at + coop_start::PROFILE) as i16;
        assert_eq!(bound, if i == 0 { 1 } else { coop_start::NO_PROFILE });
        assert!(starts.bytes[at + 0x14..at + 0x24].iter().all(|&x| x == 0));
        assert_eq!(coop_start::STARTS, 0x100);
        assert_eq!(word(points, i * 0x3c + 0x38), start.facing[1].to_bits());
    }
    assert!(root.fixups.iter().all(|f| !matches!(f.offset, 0x118 | 0x120 | 0x128)));
    opening.starts[0].bsp_index = 0;
    assert!(write_starts(&mut fresh_root(), &opening, sections).is_err());
}

#[test]
fn four_seats_name_their_roles_and_the_starts_bind_seat_zero_its_coop_profile() {
    let mut root = fresh_root();
    let opening = opening();
    let sections = Sections {
        members: &opening.members,
        composed: false,
    };
    write_starts(&mut root, &opening, sections).unwrap();
    let points = child(child(child(&root, SCRIPTING_DATA).1, 0).1, 0x20).1;
    assert_eq!(points.bytes.len(), 8 * 0x3c);
    for (seat, name) in ["coop0_chief", "coop1_arbiter", "coop2_elite", "coop3_elite"]
        .into_iter()
        .enumerate()
    {
        let at = (4 + seat) * 0x3c;
        assert!(points.bytes[at..].starts_with(name.as_bytes()), "{name}");
        assert_eq!(points.bytes[at + name.len()], 0);
    }
}

fn structure(name: &str, sound: u8) -> BspRef {
    let mut acoustics = crate::acoustics::Acoustics::default();
    let mut bytes = vec![0; h1_convert::ambience::BACKGROUND_SOUND];
    bytes[0] = sound;
    acoustics.backgrounds.push(Element {
        key: None,
        inside: None,
        bytes,
    });
    acoustics.clusters.push([0, -1]);
    BspRef {
        sbsp: TagKey::new(FourCC(*b"sbsp"), name),
        ltmp: TagKey::new(FourCC(*b"ltmp"), name),
        checksum: sound as u32,
        centroids: vec![[1.0, 2.0, 3.0]],
        acoustics,
        camera_slots: 0,
    }
}

#[test]
fn both_structure_regions_retain_their_own_cluster_sounds() {
    let mut bsps = [structure("left", 1), structure("right", 2)];
    merge_palettes(&mut bsps).unwrap();
    let mut root = fresh_root();
    write_world(&mut root, &mut Refs::new(), "test", &bsps, None).unwrap();
    let (count, descriptors) = child(&root, BSPS);
    assert_eq!(count, 2);
    for (i, b) in bsps.iter().enumerate() {
        let fields = descriptors
            .fixups
            .iter()
            .filter(|fix| {
                matches!(fix.kind,
            FixupKind::Bsp { section, .. } if section == i && fix.offset as usize / BSP == i)
            })
            .count();
        assert_eq!(fields, 3);
        let clusters = child(&root, CLUSTER_DATA).1;
        assert_eq!(word(clusters, i * CLUSTER_DATUM + 0x18), b.checksum);
        assert_eq!(half(child(clusters, (i * CLUSTER_DATUM + 8) as u32).1, 0), i as u16);
    }
    assert_eq!(child(&root, BACKGROUND_SOUNDS).0, 2);
    bsps[1].acoustics.clusters[0][0] = 2;
    assert!(merge_palettes(&mut bsps).is_err());
}

#[test]
fn composed_section_maps_both_source_members_and_rejects_unrelated_starts() {
    let mut opening = opening();
    opening.starts[0].bsp_index = 1;
    let sections = Sections {
        members: &opening.members,
        composed: true,
    };
    assert_eq!(sections.target(1), Some(0));
    assert_eq!(sections.target(3), Some(0));
    assert_eq!(sections.target(0), None);
    let mut root = fresh_root();
    write_starts(&mut root, &opening, sections).unwrap();
    let (_, starts) = child(&root, 0x100);
    for i in 0..4 {
        assert_eq!(half(starts, 0x34 * i + 0x12), 0);
    }
    assert_eq!(half(child(child(&root, SCRIPTING_DATA).1, 0).1, 0x28), 0);
    opening.starts[0].bsp_index = 2;
    assert!(write_starts(&mut fresh_root(), &opening, sections).is_err());
}

#[test]
#[ignore = "reads Sierra 117 from the owner's Halo 3 disc ($H3_ISO)"]
fn disc_sierra_117_campaign_scenario() {
    disc_scenario(false);
}

#[test]
#[ignore = "composes both Sierra 117 opening structures from $H3_ISO"]
fn disc_sierra_117_composed_scenario() {
    disc_scenario(true);
}

fn disc_scenario(composed: bool) {
    let path = crate::tests::iso_path().expect("set H3_ISO to the Halo 3 disc");
    let image = || std::fs::File::open(&path).map(std::io::BufReader::new);
    let entry = source::inventory(image().unwrap())
        .unwrap()
        .into_iter()
        .find(|e| e.info.map_id == 3010)
        .unwrap();
    let mut set = h3_map::disc::open_set(image, &entry.info.scenario).unwrap();
    let mission = source::read_mission(&mut set.main, &entry).unwrap();
    let opening = source::sierra_117_opening(&set.main, &mission).unwrap();
    let prefix = Game::Halo3.prefix();
    let structures: Vec<_> = opening
        .members
        .iter()
        .map(|m| crate::structure::convert(&mut set, m.bsp_index, prefix).unwrap())
        .collect();
    let bsps: Vec<_> = structures.iter().map(BspRef::from).collect();
    let scenario_path = set.main.tag_name(mission.scenario.id).unwrap();
    let mut level = Level {
        key: crate::structure::key(prefix, FourCC(*b"scnr"), scenario_path),
        bsps: &bsps,
        fog: None,
        items: &|o| Ok(o.key(Game::Halo3.prefix())),
        objects: &|o| Ok(o.key(Game::Halo3.prefix())),
        skies: &|o| Ok(crate::structure::key(Game::Halo3.prefix(), FourCC(*b"sky "), &o.path)),
        sound_scenery: &|_| Err("sound conversion outside this test".into()),
    };
    let output;
    let c = if composed {
        let src = read(&set.main, &mission.scenario.root, scenario_path).unwrap();
        let mut geometry = crate::structure::zone::compose(
            &mut set.main,
            &mission,
            opening.zone_index,
            prefix,
            structures.try_into().unwrap(),
        )
        .unwrap();
        let c = convert_composed(&set.main, &mission, &opening, &src, &level, &geometry).unwrap();
        output = vec![BspRef::from(&geometry.structure)];
        geometry.members.swap(0, 1);
        assert!(convert_composed(&set.main, &mission, &opening, &src, &level, &geometry).is_err());
        geometry.members.swap(0, 1);
        geometry.members[1].clusters.start += 1;
        assert!(convert_composed(&set.main, &mission, &opening, &src, &level, &geometry).is_err());
        c
    } else {
        output = bsps.clone();
        convert(&set.main, &mission, &opening, &level).unwrap()
    };
    let root = &c.root;
    let n = output.len() as u32;
    assert_eq!(half(root, SCENARIO_TYPE), 0);
    for (at, expected) in [
        (BSPS, n),
        (CLUSTER_DATA, n),
        (BSP_POINTS, n),
        (SKIES, 1),
        (0x100, 4),
        (PROFILES, 13),
        (0x1b8, 1),
        (0x1c0, 1),
        (0x238, 29),
        (FLAGS, 65),
        (0x108, 163),
        (KILL_TRIGGERS, 4),
        (0x48, 37),
        (0x90, 2),
    ] {
        assert_eq!(child(root, at).0, expected, "field {at:#x}");
    }
    assert!(root.fixups.iter().all(|f| !matches!(f.offset, 0x118 | 0x120 | 0x128)));
    let profiles = child(root, PROFILES).1;
    assert_eq!(&profiles.bytes[..13], b"chief_initial");
    assert_eq!((half(profiles, 0x30), half(profiles, 0x32)), (32, 512));
    assert_eq!((half(profiles, 0x3c), half(profiles, 0x3e)), (8, 48));
    assert_eq!(profiles.bytes[opening.coop_profile * PROFILE + 0x40], 2);
    let names = child(root, 0x48).1;
    assert_eq!(half(names, 30 * 0x24 + 0x20), 2);
    assert_eq!(half(names, 32 * 0x24 + 0x22), 1);
    let built = c.to_store().unwrap();
    assert!(built.templates.is_empty());
    let Body::Tree(tree) = &built.tag.body else {
        panic!("expected a loose scenario")
    };
    let keys: Vec<_> = tree
        .nodes
        .iter()
        .flat_map(|n| &n.fields)
        .filter_map(|(_, v)| match v {
            Stored::Ref(key) => Some(key),
            _ => None,
        })
        .collect();
    for b in &output {
        assert!(keys.contains(&&b.sbsp) && keys.contains(&&b.ltmp));
    }
    if composed {
        assert!(
            bsps.iter()
                .all(|b| !keys.contains(&&b.sbsp) && !keys.contains(&&b.ltmp))
        );
        assert_eq!(
            child(child(root, CLUSTER_DATA).1, 0x1c).0 as usize,
            output[0].centroids.len()
        );
        // One eligible scenery placement has no origin. The other fourteen
        // name the single composed section, including eight from BSP 1.
        let (n, scenery) = child(root, 0x50);
        let origins = (0..n as usize).map(|i| half(scenery, i * SCENERY_PLACEMENT + placement::ORIGIN_BSP));
        assert_eq!(origins.clone().filter(|&v| v == 0).count(), 14);
        assert_eq!(origins.filter(|&v| v == u16::MAX).count(), 1);
    }
    assert!(keys.iter().all(|k| !matches!(&k.group.0, b"itmc" | b"vehc")));
    assert!(
        keys.iter()
            .any(|k| &k.group.0 == b"weap" && k.path.ends_with("assault_rifle"))
    );
    // Exercise structure and tag-reference serialization independently of
    // asset availability. These are expected keys, not exports to the store.
    let allies = source::squads::read(&set.main, &mission).unwrap();
    let expected = squads::required(&allies).unwrap();
    assert_eq!(expected.iter().filter(|k| k.group == FourCC(*b"char")).count(), 5);
    assert_eq!(expected.iter().filter(|k| k.group == FourCC(*b"weap")).count(), 4);
    let mut with_allies = c.clone();
    let bindings = squads::write(&mut with_allies, &allies, &expected).unwrap();
    assert_eq!(bindings.groups.len(), 5);
    assert_eq!(bindings.squads, BTreeMap::from([(1, 0), (0, 1), (2, 2)]));
    assert_eq!(bindings.starts.len(), 9);
    let (n, rows) = child(&with_allies.root, 0x160);
    assert_eq!(n, 3);
    for (i, count) in [4, 1, 4].into_iter().enumerate() {
        assert_eq!(child(rows, i as u32 * 0x74 + 0x48).0, count);
        assert_eq!(half(rows, i * 0x74 + 0x2c), count as u16);
        assert_eq!(half(rows, i * 0x74 + 0x2e), count as u16);
    }
    let built = with_allies.to_store().unwrap();
    assert!(built.templates.is_empty());
    let Body::Tree(tree) = &built.tag.body else {
        panic!("expected a loose scenario")
    };
    let refs: BTreeSet<_> = tree
        .nodes
        .iter()
        .flat_map(|n| &n.fields)
        .filter_map(|(_, v)| match v {
            Stored::Ref(key) => Some(key.clone()),
            _ => None,
        })
        .collect();
    assert!(expected.is_subset(&refs));

    // Link the checkpoint against what the H2 writer actually serialized.
    // Use the name at the start of each row, never its optional node name.
    let Some((_, Stored::Block(index))) = tree.nodes[0]
        .fields
        .iter()
        .find(|(at, _)| *at == flocks::TRIGGER_VOLUMES)
    else {
        panic!("missing trigger volumes")
    };
    let volumes = &tree.nodes[*index as usize];
    assert_eq!(volumes.size as usize, flocks::TRIGGER_VOLUME);
    let mut names = vec![""; volumes.count as usize];
    for (offset, field) in &volumes.fields {
        if offset % volumes.size == 0 {
            let Stored::String(name) = field else {
                panic!("trigger name at {offset:#x}")
            };
            names[(offset / volumes.size) as usize] = name;
        }
    }
    let scripts = source::scripts::sierra_117_scripts(&set.main, &mission).unwrap();
    let linked = crate::campaign_scripts::lower(&scripts, &names);
    assert_eq!(linked.resolve("trigger_volume", b"tv_cc_01"), Some(24));
    assert_eq!(linked.resolve("trigger_volume", b"tv_cc_02"), Some(25));
    linked.checkpoint_body().unwrap();

    level.bsps = &bsps[..1];
    assert!(convert(&set.main, &mission, &opening, &level).is_err());
    level.bsps = &bsps;
    level.items = &|_| Ok(TagKey::new(FourCC(*b"itmc"), "collection"));
    assert!(convert(&set.main, &mission, &opening, &level).is_err());
}

#[test]
fn campaign_profile_uses_the_direct_weapon_and_preserves_ammo_and_damage() {
    // Decode a single invented big-endian profile through the source layout.
    struct Memory(Vec<u8>);
    impl h3_map::tag::TagMemory for Memory {
        fn read_addr(&mut self, addr: u32, len: usize) -> h3_map::Result<Vec<u8>> {
            let start = addr as usize;
            Ok(self.0[start..start + len].to_vec())
        }
    }
    let mut b = vec![0; 0x854];
    b[0x248..0x24c].copy_from_slice(&1u32.to_be_bytes());
    b[0x24c..0x250].copy_from_slice(&0x800u32.to_be_bytes());
    b[0x800..0x806].copy_from_slice(b"patrol");
    b[0x820..0x824].copy_from_slice(&0.25f32.to_be_bytes());
    b[0x828..0x82c].copy_from_slice(b"weap");
    b[0x834..0x838].copy_from_slice(&0x10002u32.to_be_bytes());
    b[0x838..0x83c].copy_from_slice(&[0, 7, 1, 2]);
    b[0x848..0x84c].fill(0xff);
    let def = h3_map::def::group(h3_map::FourCc::new("scnr").unwrap()).unwrap();
    let scenario = h3_map::tag::read_root(&mut Memory(b), h3_map::TagId(0), 0, def).unwrap();
    let row = &scenario.root.block("player_starting_profile").unwrap()[0];
    let src = Profile {
        primary: Some(Object {
            group: "weap".into(),
            path: "objects/patrol".into(),
        }),
        secondary: None,
        grenades: [2, 1, 0, 0],
    };
    let mut refs = Refs::new();
    let out = profile(row, &src, &|o| Ok(o.key(Game::Halo3.prefix())), &mut refs).unwrap();
    assert_eq!(word(&out, 0x20), 0.25f32.to_bits());
    assert_eq!((half(&out, 0x30), half(&out, 0x32)), (7, 258));
    assert_eq!(&out.bytes[0x40..], &[2, 1, 0, 0]);
    assert!(
        out.fixups
            .iter()
            .any(|f| matches!(f.kind, FixupKind::TagRef(id) if f.offset == 0x34 && id == map::TagId::NULL))
    );
    assert!(
        profile(
            row,
            &src,
            &|_| Ok(TagKey::new(FourCC(*b"itmc"), "multiplayer")),
            &mut refs
        )
        .is_err()
    );
    assert!(profile(row, &src, &|_| Err("missing".into()), &mut refs).is_err());
}
