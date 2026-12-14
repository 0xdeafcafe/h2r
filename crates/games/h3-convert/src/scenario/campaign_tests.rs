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
        homes: None,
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
        homes: None,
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
        homes: Some(&[0, 0]),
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

fn disc_scenario(composed: bool) -> hs::Scenario {
    disc_encounters(composed, false)
}

fn disc_encounters(composed: bool, ground: bool) -> hs::Scenario {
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
        if !ground {
            let steps = source::transition::opening_switches(&set.main, &mission, &opening).unwrap();
            let targets: Vec<_> = steps.iter().map(|change| {
                let active = change.members.iter().map(|m| {
                    let mut c = crate::structure::convert(&mut set, m.bsp_index, prefix).unwrap();
                    c.fogged = false;
                    c
                }).collect();
                crate::structure::zone::compose_members(
                    &mut set.main, &mission, change.to, prefix, active,
                ).unwrap()
            }).collect();
            // The river and dam share two sets of four panes. Each
            // local ID is used twice per set, once on each side.
            for zone in [9, 10] {
                let target = steps.iter().position(|s| s.to == zone).unwrap();
                let mut counts = BTreeMap::new();
                for s in &targets[target].structure.collision.surfaces {
                    if s.flags & 8 != 0 {
                        *counts.entry(s.breakable_surface).or_insert(0) += 1;
                    }
                }
                assert_eq!(counts, (0..8).map(|n| (n, 2)).collect(), "zone {zone}");
            }
            let destinations: Vec<_> = steps.iter().zip(&targets).collect();
            // Include the sound placements across the full route. Only the
            // scenario fields matter here, so supply neutral tag bounds.
            let route = Level {
                key: level.key.clone(),
                fog: None,
                sound_scenery: &|o| Ok((o.key(Game::Halo3.prefix()), [[0.; 2]; 2])),
                ..level
            };
            let joined = convert_overlap(
                &set.main, &mission, &opening, &src, &route, Some(&geometry), &destinations,
            ).unwrap();
            let (count, sounds) = child(&joined.root, layout_of(BlockKind::SoundScenery).offset);
            let hard_excluded = (0..count as usize)
                .filter(|&i| word(sounds, i * SOUND_PLACEMENT + placement::FLAGS) & 8 != 0)
                .count();
            assert_eq!(hard_excluded, 3 + 4, "turbines and turbine room");
            let field = joined.root.fixups.iter().find(|f| f.offset == 0x130).unwrap();
            let FixupKind::Block { count, child } = &field.kind else { panic!() };
            let expected = [
                (2, 0), (4, 1), (7, 2), (11, 3), (13, 4), (17, 5),
                (19, 6), (162, 6), (21, 7), (22, 7),
            ];
            assert_eq!(*count as usize, expected.len());
            for (i, (volume, from)) in expected.into_iter().enumerate() {
                assert_eq!(child.bytes[14 * i..14 * i + 6], [volume, 0, from, 0, from + 1, 0]);
            }
            joined.to_store().unwrap();
        }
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
    if ground {
        let next = source::squads::read_jungle_walk(&set.main, &mission).unwrap();
        let joined = squads::combine_ground(&allies, &next).unwrap();
        let expected = squads::required(&joined).unwrap();
        let mut linked = c.clone();
        let bindings = squads::write(&mut linked, &joined, &expected).unwrap();
        schedule_crater(&mut linked, &set.main, &mission, &bindings).unwrap();
        return fade::tests::decode(&linked.root);
    }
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
    schedule_crater(&mut with_allies, &set.main, &mission, &bindings).unwrap();
    let scheduled = fade::tests::decode(&with_allies.root);
    assert_eq!(scheduled.scripts().len(), 4);
    assert_eq!(scheduled.script("mission_jungle").unwrap().kind(), 0);
    assert_eq!(scheduled.script("enc_chief_crater").unwrap().kind(), 1);
    assert_eq!(scheduled.script("md_cc_fade_in").unwrap().kind(), 1);
    assert_eq!(scheduled.script("enc_jungle_walk").unwrap().kind(), 1);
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
    scheduled
}

#[test]
#[ignore = "runs the converted crater script tables against the owner's Xbox executable"]
fn disc_sierra_linked_encounter_starts_once_and_restores_past_the_save() {
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};

    let scenario = disc_scenario(false);
    let bytes = crate::tests::disc_halo2_executable();
    let exe = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    let mut vm = Vm::new(&scenario, &catalog, &image);
    let mut host = RecordingEngine::new(Policy::Neutral);
    host.keep = 500;
    assert_eq!(catalog.function(309).unwrap().evaluate(), 0x2a54f0);
    vm.bindings.bind(
        38,
        Box::new(|engine, _| Ok(Cell::from_short(i16::from(engine.game_time() >= 4)))),
    );
    vm.bindings.bind(
        33,
        Box::new(|engine, call| {
            let index = call.arguments[0].short();
            assert!(matches!(index, 24 | 25 | 35));
            Ok(Cell::from_bool(index == 24 && engine.game_time() >= 60))
        }),
    );
    assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
    for tick in 0..=60 {
        host.time = tick;
        assert_eq!(vm.update(&mut host), Pass::Done);
        assert!(vm.faults().is_empty(), "{:?}", vm.faults());
        if tick < 4 {
            assert!(!host.counts.contains_key(&290));
        }
        assert_eq!(vm.global(2).unwrap().short(), i16::from(tick == 60));
    }
    let alliances: Vec<_> = host.log.iter()
        .take_while(|c| c.index != 290)
        .filter(|c| c.index == 309)
        .map(|c| [c.arguments[0] as u16, c.arguments[1] as u16])
        .collect();
    assert_eq!(alliances, [[3, 1], [1, 3], [2, 1], [1, 2], [3, 2], [2, 3]]);
    let squads: Vec<_> = host
        .log
        .iter()
        .filter(|c| c.index == 290)
        .map(|c| c.arguments[0])
        .collect();
    assert_eq!(squads, [0, 1, 2]);
    let saved = vm.export_state().encode();
    let mut restored = Vm::new(&scenario, &catalog, &image);
    restored
        .import_state(VmState::decode(&saved).unwrap())
        .unwrap();
    // Enter Jungle Walk before the last crater gates. The two threads
    // advance independently. Neither may reset the other on restore.
    restored.bindings.bind(
        33,
        Box::new(|engine, call| {
            let open_at = match call.arguments[0].short() {
                row @ 25..=34 => 64 + i32::from(row - 25),
                35 => 67,
                row @ 39..=41 => 69 + i32::from(row - 39),
                other => panic!("unexpected trigger {other} after restore"),
            };
            Ok(Cell::from_bool(engine.game_time() >= open_at))
        }),
    );
    for tick in 61..=80 {
        host.time = tick;
        assert_eq!(restored.update(&mut host), Pass::Done);
        assert_eq!(
            restored.global(2).unwrap().short(),
            (tick - 62).clamp(1, 11) as i16
        );
        assert_eq!(
            restored.global(3).unwrap().short(),
            (tick - 68).clamp(0, 3) as i16
        );
        if tick == 70 {
            assert_eq!(host.counts[&588], 2);
        }
    }
    assert!(restored.faults().is_empty(), "{:?}", restored.faults());
    for (index, count) in [(290, 3), (555, 1), (449, 1), (552, 1), (588, 3)] {
        assert_eq!(host.counts.get(&index), Some(&count), "builtin {index}");
    }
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

#[test]
#[ignore = "runs Sierra's linked Jungle Walk branches against the Xbox Halo 2 executable"]
fn disc_sierra_jungle_walk_reaches_08_by_either_path_and_restores_after_06() {
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};

    let scenario = disc_encounters(true, true);
    let bytes = crate::tests::disc_halo2_executable();
    let exe = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    assert_eq!(catalog.function(6).unwrap().evaluate(), 0x2081e0);
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();

    for path in [44, 151] {
        let mut vm = Vm::new(&scenario, &catalog, &image);
        let mut host = RecordingEngine::new(Policy::Neutral);
        host.keep = 1000;
        vm.bindings
            .bind(38, Box::new(|_, _| Ok(Cell::from_short(1))));
        vm.bindings
            .bind(468, Box::new(|_, _| Ok(Cell::from_short(1))));
        // Hold Crater at its first wait. Only Jungle Walk can request
        // saves in this run. Take one of the two routes through 06.
        vm.bindings.bind(
            33,
            Box::new(move |_, call| {
                Ok(Cell::from_bool(match call.arguments[0].short() {
                    24 => false,
                    35 | 39..=43 => true,
                    44 => path == 44,
                    151 => {
                        assert_eq!(path, 151, "the first true condition short-circuits or");
                        true
                    }
                    other => panic!("unexpected trigger {other} before save 06"),
                }))
            }),
        );
        assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
        let mut changes = vec![];
        for tick in 0..=90 {
            host.time = tick;
            assert_eq!(vm.update(&mut host), Pass::Done);
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
            let control = vm.global(3).unwrap().short();
            if control > changes.len() as i16 {
                changes.push(tick);
                assert_eq!(control, changes.len() as i16);
            }
            if control == 6 {
                break;
            }
        }
        assert_eq!(changes.len(), 6);
        assert_eq!(changes[3] - changes[2], 2, "one-tick sleep then tv_jw_04");
        assert_eq!(
            changes[4] - changes[3],
            30,
            "authored default wait on tv_jw_05"
        );
        assert_eq!(host.counts[&588], 3);
        let state = vm.export_state().encode();
        let mut restored = Vm::new(&scenario, &catalog, &image);
        restored
            .import_state(VmState::decode(&state).unwrap())
            .unwrap();
        restored.bindings.bind(
            33,
            Box::new(|_, call| {
                Ok(Cell::from_bool(match call.arguments[0].short() {
                    24 => false,
                    45 | 46 => true,
                    other => panic!("unexpected trigger {other} after save 06"),
                }))
            }),
        );
        for expected in [7, 8, 8] {
            host.time += 1;
            assert_eq!(restored.update(&mut host), Pass::Done);
            assert!(restored.faults().is_empty(), "{:?}", restored.faults());
            assert_eq!(restored.global(3).unwrap().short(), expected);
        }
        let saves: Vec<_> = host
            .log
            .iter()
            .filter(|c| c.index == 588)
            .map(|c| c.tick)
            .collect();
        assert_eq!(
            saves,
            [changes[0] - 1, changes[3], changes[5], changes[5] + 1]
        );
        let squads: Vec<_> = host
            .log
            .iter()
            .filter(|c| c.index == 290)
            .map(|c| c.arguments[0])
            .collect();
        assert_eq!(squads, [0, 1, 2, 3, 5], "no re-placement on restore");
    }
}
