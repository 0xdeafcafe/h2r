use super::*;
use h3_map::TagId;
use h3_map::campaign::squads::{Condition, Group, Loadout};

fn child(b: &Block, offset: u32) -> (u32, &Block) {
    b.fixups
        .iter()
        .find_map(|f| match &f.kind {
            FixupKind::Block { count, child } if f.offset == offset => Some((*count, child)),
            _ => None,
        })
        .unwrap()
}

fn half(b: &Block, off: usize) -> i16 {
    i16::from_le_bytes(b.bytes[off..off + 2].try_into().unwrap())
}

fn entry(index: usize, path: &str) -> Palette {
    Palette {
        index,
        id: TagId::new(index as u16, 2),
        path: path.into(),
    }
}

fn fixture() -> (Converted, Allies) {
    let empty = Loadout {
        character: None,
        primary: None,
        secondary: None,
        equipment: None,
        vehicle: None,
        grenades: 0,
        vehicle_variant: String::new(),
    };
    let start = Start {
        index: 0,
        name: "johnson".into(),
        name_sid: 1687,
        place_on: 0,
        flags: 4,
        position: [1.5, -2.5, 3.0],
        facing: [0.25, -0.5],
        roll: 0.1,
        movement_distance: 0.0,
        movement_mode: 0,
        swarm_count: 0,
        bsp: 0,
        reference_frame: -1,
        seat: 0,
        loadout: empty.clone(),
        actor_variant: "sg1".into(),
        script: -1,
        activity_name: String::new(),
        activity: 0,
        activity_variant: 0,
    };
    let johnson = Fireteam {
        index: 0,
        place_on: 0,
        count: 1,
        major_upgrade: 0,
        loadout: Loadout {
            character: Some(entry(8, "johnson")),
            primary: Some(entry(10, "rifle")),
            ..empty
        },
        script: -1,
        activity_name: "stand".into(),
        activity: 0,
        starts: vec![start],
    };
    let mut marines = johnson.clone();
    marines.index = 1;
    marines.loadout.character = Some(entry(0, "marine"));
    marines.starts[0].name = "marine".into();
    marines.starts[0].loadout.primary = Some(entry(3, "pistol"));
    marines.starts[0].loadout.secondary = Some(entry(10, "rifle"));
    let allies = Allies {
        groups: vec![Group {
            index: 4,
            name: "allies".into(),
            parent: -1,
            objective: -1,
        }],
        squads: vec![Squad {
            index: 1,
            name: "squad".into(),
            condition: Condition::Solo,
            expression: TagId::new(17, 2),
            flags: 0,
            team: 0,
            parent: 4,
            zone: 0,
            trigger: 0,
            objective: 0,
            task: -1,
            fireteams: vec![johnson, marines],
        }],
    };
    let mut refs = Refs::new();
    let mut root = fresh_root();
    let key = |g, p: &str| crate::structure::key(Game::Halo3.prefix(), g, p);
    let mut existing = Block::zeroed(0x28);
    existing.tag_ref(0, refs.id(&key(WEAP, "rifle")));
    root.block(WEAPONS, 1, existing);
    (
        Converted {
            root,
            refs,
            key: key(FourCC(*b"scnr"), r"levels\solo\010_jungle\010_jungle"),
            report: Report::default(),
        },
        allies,
    )
}

#[test]
fn workertown_preserves_swarm_size_and_pool_of_alternate_locations() {
    let (mut c, mut a) = fixture();
    c.key = crate::structure::key(
        Game::Halo3.prefix(),
        FourCC(*b"scnr"),
        r"levels\solo\050_floodvoi\050_floodvoi",
    );
    let squad = &mut a.squads[0];
    squad.team = 4;
    squad.fireteams.truncate(1);
    let team = &mut squad.fireteams[0];
    team.loadout.character = Some(entry(3, "infection"));
    team.loadout.primary = None;
    team.script = 112;
    let first = &mut team.starts[0];
    first.name = "first".into();
    first.swarm_count = 3;
    first.movement_distance = 2.0;
    let second = Start {
        index: 1,
        name: "alternate".into(),
        ..first.clone()
    };
    team.starts.push(second);
    let written = required(&a).unwrap();
    write_rows(&mut c, &a, &written, Encounter::Workertown, None).unwrap();
    let (_, squads) = child(&c.root, SQUADS);
    assert_eq!(half(squads, 0x24), 4);
    assert_eq!((half(squads, 0x2c), half(squads, 0x2e)), (1, 1));
    let (n, starts) = child(squads, 0x48);
    assert_eq!(n, 2);
    for i in [0, 0x64] {
        assert_eq!(half(starts, i + 0x2e), 3);
        assert_eq!(&starts.bytes[i + 0x38..i + 0x3c], &2_f32.to_le_bytes());
        assert_eq!(half(starts, i + 0x60), -1);
    }
}

#[test]
fn remaps_sparse_slots_and_keeps_script_placement() {
    let (mut c, a) = fixture();
    let written = required(&a).unwrap();
    let b = write(&mut c, &a, &written).unwrap();
    assert_eq!(b.groups[&4], 0);
    assert_eq!(b.squads[&1], 0);
    assert_eq!(b.starts[&(1, 1, 0)], 1);
    assert_eq!(b.placements[0].1.condition, Condition::Solo);
    assert_eq!(child(&c.root, WEAPONS).0, 2);
    assert_eq!(child(&c.root, CHARACTERS).0, 2);
    let (_, s) = child(&c.root, SQUADS);
    assert_eq!((half(s, 0x2c), half(s, 0x2e)), (2, 2));
    assert_eq!(half(s, 0x26), 0);
    for off in [0x34, 0x36, 0x38, 0x3c, 0x3e, 0x42, 0x70] {
        assert_eq!(half(s, off), -1)
    }
    let (n, p) = child(s, 0x48);
    assert_eq!(n, 2);
    assert_eq!((half(p, 0x20), half(p, 0x22), half(p, 0x24)), (1, 0, -1));
    assert_eq!((half(p, 0x84), half(p, 0x86), half(p, 0x88)), (0, 1, 0));
    assert_eq!(&p.bytes[0x18..0x1c], &(-0.5_f32).to_le_bytes());
    assert_eq!(half(p, 0x60), -1);
    assert!(
        p.fixups
            .iter()
            .any(|f| f.offset == 0x30 && f.kind == FixupKind::StringId("sg1".into()))
    );
    assert!(write(&mut c, &a, &written).is_err());
}

#[test]
fn squad_character_uses_resolved_starts_including_overrides() {
    let (mut c, mut a) = fixture();
    let team = &mut a.squads[0].fireteams[0];
    team.starts[0].loadout.character = Some(entry(0, "marine"));
    write(&mut c, &a, &required(&a).unwrap()).unwrap();
    let (_, squads) = child(&c.root, SQUADS);
    let (_, locations) = child(squads, 0x48);
    assert_eq!(half(squads, 0x36), 0);
    assert_eq!(half(locations, 0x20), 0);
    assert_eq!(half(locations, 0x64 + 0x20), 0);
}

#[test]
fn no_unit_or_other_game_substitution_and_no_partial_writes() {
    let (mut c, mut a) = fixture();
    let before = c.root.clone();
    let mut written = required(&a).unwrap();
    let johnson = crate::structure::key(Game::Halo3.prefix(), CHAR, "johnson");
    assert!(written.remove(&johnson));
    written.insert(TagKey::new(FourCC(*b"bipd"), &johnson.path));
    written.insert(TagKey::new(CHAR, "johnson"));
    assert!(
        write(&mut c, &a, &written)
            .unwrap_err()
            .to_string()
            .contains("johnson")
    );
    assert_eq!(c.root, before);
    written.insert(johnson);
    a.squads[0].fireteams[1].count = 0;
    assert!(write(&mut c, &a, &written).is_err());
    assert_eq!(c.root, before);
    a.squads[0].fireteams[1].count = 1;
    a.squads[0].fireteams[1].loadout.character = Some(entry(8, "marine"));
    assert!(required(&a).is_err());
}

fn opening_squads() -> [Squad; 3] {
    let (_, fixture) = fixture();
    [
        (1, "sq_johnson_marines", Condition::Always),
        (0, "sq_arbiter", Condition::Solo),
        (2, "sq_marines", Condition::AtMostPlayers(2)),
    ]
    .map(|(index, name, condition)| Squad {
        index,
        name: name.into(),
        condition,
        expression: TagId::new(index as u16, 2),
        ..fixture.squads[0].clone()
    })
}

fn placement_bindings(squads: &[Squad; 3]) -> Bindings<'_> {
    // Deliberately use a third order, distinct from the source table and
    // the order of calls. Only the destination indices belong in H2 atoms.
    Bindings {
        placements: vec![(2, &squads[0]), (0, &squads[1]), (1, &squads[2])],
        squads: BTreeMap::from([(1, 2), (0, 0), (2, 1)]),
        starts: BTreeMap::new(),
        groups: BTreeMap::new(),
    }
}

#[test]
fn rejects_changed_conditions_and_unresolved_squads_before_linking() {
    let mut nodes = super::super::fade::Syntax::new();
    let (_, head) = nodes.typed_call(0, "begin", 4);
    let original = (nodes.0.clone(), nodes.1.clone());
    let mut source = opening_squads();
    let mut bad = placement_bindings(&source);
    bad.squads.remove(&0);
    assert!(append_placements(&mut nodes, head, &bad).is_err());
    let mut bad = placement_bindings(&source);
    bad.placements.pop();
    assert!(append_placements(&mut nodes, head, &bad).is_err());
    source[2].condition = Condition::AtMostPlayers(3);
    assert!(append_placements(&mut nodes, head, &placement_bindings(&source)).is_err());
    assert_eq!((nodes.0, nodes.1), original);
}

// The fixture supplies a caller. Only the three sibling statements and
// their operands come from append_placements.
fn linked_branch() -> hs::Scenario {
    let source = opening_squads();
    let mut nodes = super::super::fade::Syntax::new();
    let (root, head) = nodes.typed_call(0, "begin", 4);
    let last = append_placements(&mut nodes, head, &placement_bindings(&source)).unwrap();
    decode_branch(nodes, root, last)
}

fn decode_branch(nodes: super::super::fade::Syntax, root: usize, last: usize) -> hs::Scenario {
    let mut bytes = Block::zeroed(ROOT + 0x28);
    name32(&mut bytes, ROOT, "encounter").unwrap();
    let root_id = ((half(&nodes.0, root * 20) as u16 as u32) << 16) | root as u32;
    bytes.put_u16(ROOT + 0x22, 4).put_u32(ROOT + 0x24, root_id);
    bytes.put_u32(0x1b8, 1).put_u32(0x1bc, ROOT as u32);
    let address = bytes.bytes.len() as u32;
    bytes
        .put_u32(0x238, (nodes.0.bytes.len() / 20) as u32)
        .put_u32(0x23c, address);
    bytes.bytes.extend_from_slice(&nodes.0.bytes);
    let address = bytes.bytes.len() as u32;
    bytes
        .put_u32(0x1b0, nodes.1.len() as u32)
        .put_u32(0x1b4, address);
    bytes.bytes.extend_from_slice(&nodes.1);
    let hs = hs::Scenario::decode(&bytes.bytes, 0).unwrap();
    assert_eq!(hs.nodes()[last].opcode(), 2);
    assert_eq!(hs.nodes()[last].next(), hs::Datum::NULL);
    hs
}

#[test]
fn typed_sierra_squad_atoms_use_h2_indices_and_names() {
    let scenario = linked_branch();
    let atoms: Vec<_> = scenario
        .nodes()
        .iter()
        .filter(|n| n.atom() && n.value_type() == 19)
        .map(|n| {
            assert_eq!((n.opcode(), n.flags(), n.next()), (19, 9, hs::Datum::NULL));
            (scenario.string(n.string_offset()).unwrap(), n.data())
        })
        .collect();
    assert_eq!(
        atoms,
        [
            ("sq_johnson_marines", 2),
            ("sq_arbiter", 0),
            ("sq_marines", 1)
        ]
    );
    let names = scenario.builtin_names().unwrap();
    for (opcode, name) in [
        (2, "if"),
        (18, "<="),
        (25, "not"),
        (28, "players"),
        (38, "list_count"),
        (290, "ai_place"),
        (569, "game_is_cooperative"),
    ] {
        assert_eq!(names[&opcode], name);
    }
    let bound = scenario
        .nodes()
        .iter()
        .find(|n| n.atom() && n.opcode() == 8)
        .unwrap();
    assert_eq!((bound.value_type(), bound.data()), (8, 2));
    assert_eq!(
        scenario.reachable(scenario.roots()).unwrap().len(),
        scenario.nodes().len()
    );
}

#[test]
#[ignore = "verifies Sierra's branches on the owner's Xbox Halo 2 executable"]
fn disc_sierra_ally_placements_follow_solo_and_coop_counts() {
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage};

    let scenario = linked_branch();
    let bytes = crate::tests::disc_halo2_executable();
    let exe = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    for (op, evaluator) in [
        (2, 0x207ef0),
        (18, 0x208570),
        (25, 0x2a0c40),
        (28, 0x2a0d10),
        (38, 0x2a1060),
        (290, 0x2a4fd0),
        (569, 0x2a9a30),
    ] {
        assert_eq!(catalog.function(op).unwrap().evaluate(), evaluator);
    }
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    for (count, coop, expected) in [
        (1, false, vec![2, 0, 1]),
        (1, true, vec![2, 1]),
        (2, true, vec![2, 1]),
        (3, true, vec![2]),
        (4, true, vec![2]),
    ] {
        let mut vm = Vm::new(&scenario, &catalog, &image);
        vm.bindings
            .bind(569, Box::new(move |_, _| Ok(Cell::from_bool(coop))));
        vm.bindings.bind(28, Box::new(|_, _| Ok(Cell(42))));
        vm.bindings.bind(
            38,
            Box::new(move |_, call| {
                assert_eq!(call.arguments, &[Cell(42)]);
                Ok(Cell::from_short(count))
            }),
        );
        let mut host = RecordingEngine::new(Policy::Neutral);
        host.keep = 8;
        assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
        assert_eq!(vm.update(&mut host), Pass::Done);
        assert!(vm.faults().is_empty(), "{:?}", vm.faults());
        let placed: Vec<_> = host
            .log
            .iter()
            .filter(|c| c.index == 290)
            .map(|c| c.arguments[0])
            .collect();
        assert_eq!(placed, expected, "{count} players, cooperative={coop}");
    }
}

fn jungle_fixture() -> (Allies, Allies) {
    let (_, mut opening) = fixture();
    opening.squads = opening_squads().into();
    let mut groups = opening.groups.clone();
    for index in [7, 10] {
        groups.push(Group {
            index,
            parent: 4,
            name: format!("group_{index}"),
            objective: -1,
        });
    }
    let mut squads = vec![];
    let templates: &[(usize, &str, u32, &[&[i16]])] = &[
        (8, "sq_jw_phantom_01", 32, &[&[378]]),
        (12, "sq_jw_phantom_05", 38, &[&[382]]),
        (13, "sq_jw_u_cov_01", 0, &[&[-1, -1], &[-1, 126, 127, -1]]),
        (14, "sq_jw_u_grunts_01", 0, &[&[121, 122, 125]]),
    ];
    for &(index, name, flags, scripts) in templates {
        let phantom = index < 13;
        let mut squad = Squad {
            index,
            name: name.into(),
            flags,
            parent: if phantom { 7 } else { 10 },
            zone: 1,
            objective: 3,
            expression: TagId::new(index as u16, 2),
            condition: if index == 14 {
                Condition::HeroicOrHigher
            } else {
                Condition::Always
            },
            fireteams: vec![],
            ..opening.squads[0].clone()
        };
        for (i, &scripts) in scripts.iter().enumerate() {
            let brute = index == 13 && i == 0;
            let mut team = opening.squads[0].fireteams[0].clone();
            team.index = i;
            team.activity_name.clear();
            team.major_upgrade = if brute { 4 } else { 0 };
            team.count = if brute { 1 } else { scripts.len() as i16 };
            team.loadout.character = Some(if brute {
                entry(11, "brute")
            } else {
                entry(4, "grunt")
            });
            team.loadout.vehicle = phantom.then(|| entry(0, "phantom"));
            team.loadout.primary = (!phantom).then(|| entry(4, "low"));
            let base = team.starts.pop().unwrap();
            for (j, &script) in scripts.iter().enumerate() {
                let mut start = Start {
                    index: j,
                    bsp: 1,
                    seat: if index == 8 { 3 } else { 0 },
                    place_on: if brute { [3, 12][j] } else { 0 },
                    script,
                    ..base.clone()
                };
                if brute && j == 1 {
                    start.loadout.primary = Some(entry(5, "high"));
                }
                team.starts.push(start);
            }
            squad.fireteams.push(team);
        }
        squads.push(squad);
    }
    (opening, Allies { groups, squads })
}

#[test]
fn jungle_walk_resolves_palettes_and_keeps_one_brute_per_difficulty() {
    let (opening, jungle) = jungle_fixture();
    let all = combine(&opening, &jungle).unwrap();
    let keys = required(&all).unwrap();
    assert!(keys.iter().any(|k| k.group == VEHI));
    let (mut c, _) = fixture();
    let b = write(&mut c, &all, &keys).unwrap();
    assert_eq!(b.groups.len(), 3, "shared parent appears once");
    assert_eq!(b.starting_location((13, 0, 0)), Some((5, 0)));
    assert_eq!(b.starting_location((13, 0, 1)), Some((6, 0)));
    assert_eq!(b.starting_location((13, 1, 3)), Some((7, 3)));
    assert_eq!(b.starting_location((14, 0, 2)), Some((8, 2)));
    assert_eq!(child(&c.root, VEHICLES).0, 1);
    let (count, squads) = child(&c.root, SQUADS);
    assert_eq!(count, 9);
    let starts = |i: u32| child(squads, 0x74 * i + 0x48);
    assert_eq!(half(starts(3).1, 0x28), 0);
    assert_eq!(half(starts(3).1, 0x2a), 3);
    assert_eq!(half(starts(4).1, 0x2a), 0);
    assert_eq!(half(starts(4).1, 0x60), -1, "no foreign command script");
    assert_eq!([5, 6, 7, 8].map(|i| starts(i).0), [1, 1, 4, 3]);
    assert_ne!(half(starts(5).1, 0x22), half(starts(6).1, 0x22));
    assert_eq!([5, 6, 7].map(|i| half(squads, i * 0x74 + 0x30)), [4, 4, 0]);
    assert!(!b.jungle_walk_losses().is_empty());

    let ground = combine_ground(&opening, &jungle).unwrap();
    let ground_keys = required(&ground).unwrap();
    assert!(ground_keys.iter().all(|k| k.group != VEHI));
    let (mut c, _) = fixture();
    let before = c.root.clone();
    assert!(write(&mut c, &all, &ground_keys).is_err());
    assert_eq!(c.root, before);
    let b = write(&mut c, &ground, &ground_keys).unwrap();
    assert!(b.has_jungle_walk());
    assert_eq!(b.starting_location((13, 0, 1)), Some((4, 0)));
    let (count, squads) = child(&c.root, SQUADS);
    assert_eq!(count, 7);
    let [low, high, common, bonus] = [3, 4, 5, 6].map(|i| {
        let character = half(squads, i * 0x74 + 0x36);
        let (n, starts) = child(squads, i as u32 * 0x74 + 0x48);
        assert!(character >= 0);
        for index in 0..n as usize {
            assert_eq!(half(starts, index * 0x64 + 0x20), character);
        }
        character
    });
    assert_eq!(low, high);
    assert_eq!(common, bonus);
    assert_ne!(low, common);
    assert!(
        b.jungle_walk_losses()
            .iter()
            .any(|s| s.contains("omitted sq_jw_phantom"))
    );
}

#[test]
fn jungle_walk_refuses_changed_masks_scripts_and_call_order() {
    let (opening, jungle) = jungle_fixture();
    let mut bad = jungle.clone();
    bad.squads[2].fireteams[0].starts[1].place_on = 3;
    assert!(combine(&opening, &bad).is_err());
    let mut bad = jungle.clone();
    bad.squads[0].fireteams[0].starts[0].script = 99;
    assert!(combine_ground(&opening, &bad).is_err());
    let mut bad = jungle.clone();
    bad.squads.swap(2, 3);
    assert!(combine(&opening, &bad).is_err());
    let mut all = combine_ground(&opening, &jungle).unwrap();
    all.squads[4].condition = Condition::Always;
    let (mut c, _) = fixture();
    let before = c.root.clone();
    assert!(write(&mut c, &all, &required(&all).unwrap()).is_err());
    assert_eq!(before, c.root);
}

fn jungle_branch(b: &Bindings<'_>) -> hs::Scenario {
    let mut nodes = super::super::fade::Syntax::new();
    let (root, head) = nodes.typed_call(0, "begin", 4);
    let last = append_jungle_walk(&mut nodes, head, b).unwrap();
    decode_branch(nodes, root, last)
}

#[test]
fn jungle_walk_uses_xbox_enum_operands_and_separate_placement_runs() {
    let (opening, jungle) = jungle_fixture();
    let all = combine(&opening, &jungle).unwrap();
    let (mut c, _) = fixture();
    let b = write(&mut c, &all, &required(&all).unwrap()).unwrap();
    let mut nodes = super::super::fade::Syntax::new();
    let (root, head) = nodes.typed_call(0, "begin", 4);
    let last = append_placements(&mut nodes, head, &b).unwrap();
    let first = decode_branch(nodes, root, last);
    assert_eq!(
        first
            .nodes()
            .iter()
            .filter(|n| n.atom() && n.opcode() == 19)
            .count(),
        3
    );
    let second = jungle_branch(&b);
    let names = second.builtin_names().unwrap();
    assert_eq!(names[&468], "game_difficulty_get");
    assert_eq!(names[&17], ">=");
    assert_eq!(names[&290], "ai_place");
    let heroic: Vec<_> = second
        .nodes()
        .iter()
        .filter(|n| n.atom() && n.opcode() == 44)
        .map(|n| {
            (
                n.value_type(),
                n.data(),
                second.string(n.string_offset()).unwrap(),
            )
        })
        .collect();
    assert_eq!(heroic, [(44, 2, "heroic"); 2]);
    assert_eq!(
        second.reachable(second.roots()).unwrap().len(),
        second.nodes().len()
    );
}

#[test]
#[ignore = "requires the original Sierra 117 scenario and Xbox Halo 2 executable"]
fn disc_sierra_jungle_walk_places_exclusive_brutes_and_heroic_reinforcements() {
    use h3_map::campaign as source;
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage};

    let path = crate::tests::iso_path().expect("set H3_ISO to the Halo 3 disc");
    let image = || std::fs::File::open(&path).map(std::io::BufReader::new);
    let entry = source::inventory(image().unwrap())
        .unwrap()
        .into_iter()
        .find(|e| e.info.map_id == 3010)
        .unwrap();
    let mut set = h3_map::disc::open_set(image, &entry.info.scenario).unwrap();
    let mission = source::read_mission(&mut set.main, &entry).unwrap();
    let opening = source::squads::read(&set.main, &mission).unwrap();
    let jungle = source::squads::read_jungle_walk(&set.main, &mission).unwrap();
    let bytes = crate::tests::disc_halo2_executable();
    let exe = xbe::Xbe::parse(&bytes).unwrap();
    for (all, base) in [
        (combine_ground(&opening, &jungle).unwrap(), 3_u32),
        (combine(&opening, &jungle).unwrap(), 5),
    ] {
        // These tests check the scenario records and bytecode, without
        // claiming the referenced assets have been exported.
        let (mut c, _) = fixture();
        let b = write(&mut c, &all, &required(&all).unwrap()).unwrap();
        let scenario = jungle_branch(&b);
        let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
        catalog.observe(&scenario).unwrap();
        assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
        assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
        for (op, evaluator) in [(17, 0x208570), (468, 0x2a8d30), (290, 0x2a4fd0)] {
            assert_eq!(catalog.function(op).unwrap().evaluate(), evaluator);
        }
        let image = VmImage::from_xbe(&exe, &catalog).unwrap();
        for difficulty in 0..=3 {
            let mut vm = Vm::new(&scenario, &catalog, &image);
            vm.bindings
                .bind(468, Box::new(move |_, _| Ok(Cell::from_short(difficulty))));
            let mut host = RecordingEngine::new(Policy::Neutral);
            host.keep = 8;
            assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
            assert_eq!(vm.update(&mut host), Pass::Done);
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
            let placed: Vec<_> = host
                .log
                .iter()
                .filter(|c| c.index == 290)
                .map(|c| c.arguments[0])
                .collect();
            let mut expected: Vec<_> = (3..base).collect();
            expected.extend([base + u32::from(difficulty >= 2), base + 2]);
            if difficulty >= 2 {
                expected.push(base + 3);
            }
            assert_eq!(placed, expected, "difficulty={difficulty}, base={base}");
        }
    }
}

#[test]
#[ignore = "requires the original Sierra 117 scenario and Xbox Halo 2 executable"]
fn disc_grunt_camp_placements_and_task_groups() {
    use super::super::fade;
    use h3_map::campaign as source;
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};

    let path = crate::tests::iso_path().expect("set H3_ISO to the Halo 3 disc");
    let image = || std::fs::File::open(&path).map(std::io::BufReader::new);
    let entry = source::inventory(image().unwrap()).unwrap().into_iter()
        .find(|e| e.info.map_id == 3010).unwrap();
    let mut set = h3_map::disc::open_set(image, &entry.info.scenario).unwrap();
    let mission = source::read_mission(&mut set.main, &entry).unwrap();
    let opening = source::squads::read(&set.main, &mission).unwrap();
    let jungle = source::squads::read_jungle_walk(&set.main, &mission).unwrap();
    let camp = source::squads::read_grunt_camp(&set.main, &mission).unwrap();
    let ground = combine_ground(&opening, &jungle).unwrap();
    let all = combine_grunt_camp(&ground, &camp).unwrap();
    let (mut c, _) = fixture();
    let mut missing = required(&all).unwrap();
    missing.retain(|k| !k.path.ends_with("jackal_sniper"));
    assert!(write(&mut c, &all, &missing).is_err());
    let b = write(&mut c, &all, &required(&all).unwrap()).unwrap();
    assert!(b.has_grunt_camp());
    assert_eq!(b.starting_location((28,0,0)),Some((17,0)));
    assert_eq!(b.starting_location((28,0,1)),Some((18,1)));
    assert_eq!(b.starting_location((28,1,2)),Some((19,2)));
    let (count,rows) = child(&c.root,0x160);
    assert_eq!(count,26);
    assert_eq!(child(rows,18*0x74+0x48).0,2);
    assert_eq!(half(rows,18*0x74+0x2c),1);
    assert_eq!(half(rows,10*0x74+0x2c),5);
    assert_eq!(child(rows,10*0x74+0x48).0,8);
    let bytes = crate::tests::disc_halo2_executable();
    let exe = xbe::Xbe::parse(&bytes).unwrap();
    // Compile only the three source placement fragments. The route tests
    // exercise the independent mission dispatch and volume waits.
    for (difficulty,control,total,infantry,jackals,reinforce) in [
        (0,0,0,0,0,false), (1,1,11,0,0,false), (1,1,10,10,3,true),
        (2,4,19,10,3,true), (3,4,19,11,4,false),
    ] {
        let mut n = fade::Syntax::new();
        let mut globals=Block::zeroed(0x28);
        name32(&mut globals,0,"g_gc_obj_control").unwrap();
        let init=n.push(7,7,9,u32::MAX,control);
        globals.put_u16(0x20,7).put_u32(0x24,fade::datum(init));
        let (begin,head)=n.typed_call(0,"begin",4);
        let tail=append_grunt_camp(&mut n,head,&b).unwrap();
        let tail=append_grunt_jackals(&mut n,tail,&b,&mut globals).unwrap();
        append_grunt_reinforcements(&mut n,tail,&b,0).unwrap();
        let mut scripts=Block::zeroed(0x28);
        name32(&mut scripts,0,"placement_test").unwrap();
        scripts.put_u16(0x22,4).put_u32(0x24,fade::datum(begin));
        let mut root=Block::zeroed(ROOT);
        fade::install(&mut root,n,scripts,globals);
        let scenario=fade::tests::decode(&root);
        let mut catalog=hs::Catalog::from_xbe(&exe).unwrap();
        catalog.observe(&scenario).unwrap();
        assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes,0);
        assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
        let image=VmImage::from_xbe(&exe,&catalog).unwrap();
        let mut vm=Vm::new(&scenario,&catalog,&image);
        let mut host=RecordingEngine::new(Policy::Neutral);
        host.keep=512;
        vm.bindings.bind(468,Box::new(move |_,_|Ok(Cell::from_short(difficulty))));
        assert_eq!(vm.initialize(&mut host).unwrap(),Pass::Done);
        assert_eq!(vm.update(&mut host),Pass::Done);
        assert!(vm.faults().is_empty(),"{:?}",vm.faults());
        let saved=vm.export_state().encode();
        vm=Vm::new(&scenario,&catalog,&image);
        vm.import_state(VmState::decode(&saved).unwrap()).unwrap();
        vm.bindings.bind(468,Box::new(move |_,_|Ok(Cell::from_short(difficulty))));
        let counts=[(17,total),(18,infantry),(19,jackals)]
            .map(|(i,count)|(0x4000_0000 | b.groups[&i] as u32,count));
        vm.bindings.bind(326,Box::new(move |_,call|{
            let count=counts.iter().find(|(g,_)|*g==call.arguments[0].0).unwrap().1;
            Ok(Cell::from_short(count))
        }));
        for tick in 1..=40 {
            host.time=tick;
            assert_eq!(vm.update(&mut host),Pass::Done);
            assert!(vm.faults().is_empty(),"{:?}",vm.faults());
        }
        let placed:Vec<_>=host.log.iter().filter(|c|c.index==290).collect();
        let mut expected=vec![if difficulty>=2 {8}else{7},9,10,11,12];
        if difficulty>=2 {expected.extend([14,15,16]);}
        assert!(placed.iter().filter(|c|c.tick==0).map(|c|c.arguments[0]).eq(expected));
        let mut random=Vec::new();
        for c in &placed {
            if c.arguments[0]>=22 {
                assert_eq!(c.tick,1);
                assert!(c.arguments[0]<=25 && !random.contains(&c.arguments[0]));
                random.push(c.arguments[0]);
            }
        }
        assert_eq!(random.len(),[4,0,2,4][difficulty as usize]);
        let actual:Vec<_>=placed.iter().map(|c|c.arguments[0]).filter(|i|(17..22).contains(i)).collect();
        let expected=if reinforce {vec![if difficulty>=2 {18}else{17},19,20,21]}else{vec![]};
        assert_eq!(actual,expected);
    }
}

#[test]
#[ignore = "reads Sierra 117 from H3_ISO and the Halo 2 executable"]
fn disc_path_a_retains_both_waves_across_resume() {
    use super::super::fade;
    use h3_map::campaign as source;
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};

    let path = crate::tests::iso_path().expect("set H3_ISO to the Halo 3 disc");
    let image = || std::fs::File::open(&path).map(std::io::BufReader::new);
    let entry = source::inventory(image().unwrap())
        .unwrap()
        .into_iter()
        .find(|e| e.info.map_id == 3010)
        .unwrap();
    let mut set = h3_map::disc::open_set(image, &entry.info.scenario).unwrap();
    let mission = source::read_mission(&mut set.main, &entry).unwrap();
    let opening = source::squads::read(&set.main, &mission).unwrap();
    let jungle = source::squads::read_jungle_walk(&set.main, &mission).unwrap();
    let camp = source::squads::read_grunt_camp(&set.main, &mission).unwrap();
    let path_a = source::squads::read_path_a(&set.main, &mission).unwrap();
    let ground = combine_ground(&opening, &jungle).unwrap();
    assert!(combine_path_a(&ground, &path_a).is_err());
    let prior = combine_grunt_camp(&ground, &camp).unwrap();
    let all = combine_path_a(&prior, &path_a).unwrap();
    assert_eq!(required(&all).unwrap(), required(&prior).unwrap());
    let mut broken = path_a.clone();
    broken.squads[2].condition = Condition::Always;
    assert!(combine_path_a(&prior, &broken).is_err());
    let (mut c, _) = fixture();
    let b = write(&mut c, &all, &required(&prior).unwrap()).unwrap();
    assert!(b.has_grunt_camp() && b.has_path_a());
    assert_eq!(b.starting_location((45, 0, 1)), Some((27, 0)));
    assert_eq!(b.starting_location((46, 1, 3)), Some((35, 3)));
    assert_eq!(b.starting_location((44, 0, 0)), Some((32, 0)));
    let (count, rows) = child(&c.root, 0x160);
    assert_eq!(count, 38);
    let (_, marine) = child(rows, 32 * 0x74 + 0x48);
    assert_eq!(half(marine, 0x22), -1);
    assert_eq!(half(marine, 0x24), -1);
    assert_eq!(half(rows, 35 * 0x74 + 0x2c), 3);
    assert_eq!(child(rows, 35 * 0x74 + 0x48).0, 4);

    // Test placement fragments on either side of a saved sleep. The
    // route scheduler owns the intervening volume waits and checkpoints.
    let mut n = fade::Syntax::new();
    let (begin, head) = n.typed_call(0, "begin", 4);
    let tail = append_path_a(&mut n, head, &b).unwrap();
    let (sleep, args) = n.typed_call(19, "sleep", 4);
    let delay = n.push(7, 7, 9, u32::MAX, 1);
    n.link(tail, sleep);
    n.link(args, delay);
    let last = append_path_a_upper(&mut n, sleep, &b).unwrap();
    let scenario = decode_branch(n, begin, last);
    let bytes = crate::tests::disc_halo2_executable();
    let exe = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    for difficulty in 0..=3 {
        let mut host = RecordingEngine::new(Policy::Neutral);
        host.keep = 256;
        let mut vm = Vm::new(&scenario, &catalog, &image);
        vm.bindings
            .bind(468, Box::new(move |_, _| Ok(Cell::from_short(difficulty))));
        assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
        assert_eq!(vm.update(&mut host), Pass::Done);
        assert!(vm.faults().is_empty(), "{:?}", vm.faults());
        let saved = vm.export_state().encode();
        vm = Vm::new(&scenario, &catalog, &image);
        vm.import_state(VmState::decode(&saved).unwrap()).unwrap();
        vm.bindings
            .bind(468, Box::new(move |_, _| Ok(Cell::from_short(difficulty))));
        for tick in 1..=2 {
            host.time = tick;
            assert_eq!(vm.update(&mut host), Pass::Done);
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
        }
        let placed = host
            .log
            .iter()
            .filter(|c| c.index == 290)
            .map(|c| (c.tick, c.arguments[0]));
        let (first, upper) = if difficulty >= 2 {
            (&[27, 28, 29, 30, 31, 32][..], &[34, 35, 36, 37][..])
        } else {
            (&[26, 28, 32][..], &[33, 35, 36][..])
        };
        assert!(
            placed.eq(first
                .iter()
                .map(|&i| (0, i))
                .chain(upper.iter().map(|&i| (1, i))))
        );
    }
}

#[test]
#[ignore = "reads Sierra 117 and the Halo 2 Xbox executable"]
fn disc_substation_reverts_and_ground_reinforcements() {
    use super::super::fade;
    use h3_map::campaign as source;
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};
    let iso = crate::tests::iso_path().expect("set H3_ISO");
    let image = || std::fs::File::open(&iso).map(std::io::BufReader::new);
    let entry = source::inventory(image().unwrap())
        .unwrap()
        .into_iter()
        .find(|e| e.info.map_id == 3010)
        .unwrap();
    let mut set = h3_map::disc::open_set(image, &entry.info.scenario).unwrap();
    let mission = source::read_mission(&mut set.main, &entry).unwrap();
    let map = &set.main;
    let route = source::scripts::sierra_117_scripts(map, &mission)
        .unwrap()
        .jungle_route(map, &mission)
        .unwrap();
    let opening = source::squads::read(map, &mission).unwrap();
    let jungle = source::squads::read_jungle_walk(map, &mission).unwrap();
    let camp = source::squads::read_grunt_camp(map, &mission).unwrap();
    let path = source::squads::read_path_a(map, &mission).unwrap();
    let station = source::squads::read_substation(map, &mission).unwrap();
    let prior = combine_grunt_camp(&combine_ground(&opening, &jungle).unwrap(), &camp).unwrap();
    assert!(combine_substation(&prior, &station).is_err());
    let path = combine_path_a(&prior, &path).unwrap();
    let all = combine_substation(&path, &station).unwrap();
    let (mut c, _) = fixture();
    let mut missing = required(&all).unwrap();
    missing.retain(|key| key.group != VEHI);
    assert!(write(&mut c, &all, &missing).is_err());
    let b = write(&mut c, &all, &required(&all).unwrap()).unwrap();
    assert!(b.has_path_a() && b.has_substation());
    assert_eq!(b.starting_location((55, 2, 0)), Some((40, 0)));
    assert_eq!(b.starting_location((55, 2, 1)), Some((39, 0)));
    assert_eq!(b.starting_location((73, 1, 5)), Some((58, 5)));
    let (count, rows) = child(&c.root, 0x160);
    assert_eq!(count, 63);
    let (low, lo) = child(rows, 39 * 0x74 + 0x48);
    let (high, hi) = child(rows, 40 * 0x74 + 0x48);
    assert_eq!((low, high), (2, 3));
    assert_eq!(half(lo, 0x28), -1);
    assert!(half(hi, 0x28) >= 0);
    assert_eq!(half(rows, 40 * 0x74 + 0x2c), 2);
    let names = [
        "tv_enc_substation",
        "tv_ss_01",
        "tv_ss_02",
        "tv_ss_03",
        "tv_ss_04",
        "tv_ss_05",
        "tv_ss_06",
        "tv_ss_07",
        "tv_ss_08",
        "tv_ss_09",
        "tv_ss_10",
    ];
    let mut n = fade::Syntax::new();
    let (root, head) = n.typed_call(0, "begin", 4);
    let mut scripts = Block::zeroed(0x28);
    name32(&mut scripts, 0, "test_dispatch").unwrap();
    scripts.put_u16(0x22, 4).put_u32(0x24, fade::datum(root));
    let mut globals = Block::zeroed(0);
    schedule_substation(&mut n, head, &mut scripts, &mut globals, &b, &route, &names).unwrap();
    let mut root = Block::zeroed(ROOT);
    fade::install(&mut root, n, scripts, globals);
    let scenario = fade::tests::decode(&root);
    let bytes = crate::tests::disc_halo2_executable();
    let exe = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    for difficulty in 0..=3 {
        let mut host = RecordingEngine::new(Policy::Neutral);
        host.keep = 2048;
        let mut vm = Vm::new(&scenario, &catalog, &image);
        vm.bindings
            .bind(468, Box::new(move |_, _| Ok(Cell::from_short(difficulty))));
        vm.bindings.bind(
            33,
            Box::new(|e, call| {
                let v = call.arguments[0].short();
                assert!((0..=10).contains(&v));
                Ok(Cell::from_bool(e.game_time() >= i32::from(v) * 40))
            }),
        );
        let marines = 0x4000_0000 | b.groups[&5] as u32;
        let infantry = 0x4000_0000 | b.groups[&30] as u32;
        let low = difficulty % 2 == 0;
        vm.bindings.bind(
            326,
            Box::new(move |_, call| {
                let id = call.arguments[0].0;
                assert!(id == marines || id == infantry);
                Ok(Cell::from_short(if id == marines {
                    if low { 4 } else { 5 }
                } else if low {
                    6
                } else {
                    7
                }))
            }),
        );
        assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
        let mut controls = vec![];
        for tick in 0..=460 {
            host.time = tick;
            assert_eq!(vm.update(&mut host), Pass::Done);
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
            if host.counts.get(&588).copied().unwrap_or(0) as usize > controls.len() {
                let control = vm.global(0).unwrap().short();
                controls.push(control);
                if matches!(control, 1 | 8) {
                    let state = vm.export_state().encode();
                    vm.import_state(VmState::decode(&state).unwrap()).unwrap();
                }
            }
        }
        assert_eq!(controls, [0, 1, 2, 4, 5, 6, 7, 8, 9, 10]);
        let mut expected = if difficulty >= 2 {
            vec![
                38, 40, 42, 43, 45, 46, 48, 49, 50, 51, 52, 53, 54, 55, 57, 58, 60, 61, 62,
            ]
        } else {
            vec![38, 39, 41, 43, 44, 46, 47, 49, 55, 56, 58, 59, 61]
        };
        let placed: Vec<_> = host
            .log
            .iter()
            .filter(|c| matches!(c.index, 290 | 291))
            .collect();
        assert!(placed.iter().map(|c| c.arguments[0]).eq(expected.drain(..)));
        let rear = placed.iter().find(|c| c.arguments[0] == 55).unwrap();
        assert_eq!(rear.tick < 160, low);
        if difficulty >= 2 {
            let snipers = placed.iter().find(|c| c.index == 291).unwrap();
            assert_eq!(snipers.arguments[1], (difficulty - 1) as u32);
        }
        assert_eq!(host.counts.contains_key(&295), !low);
        assert_eq!(host.counts[&293], 28);
    }
}

#[test]
#[ignore = "reads Sierra 117 and the Halo 2 Xbox executable"]
fn disc_path_b_random_placements_and_checkpoint_controls() {
    use super::super::fade;
    use h3_map::campaign as source;
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};
    let iso = crate::tests::iso_path().expect("set H3_ISO");
    let image = || std::fs::File::open(&iso).map(std::io::BufReader::new);
    let entry = source::inventory(image().unwrap())
        .unwrap()
        .into_iter()
        .find(|e| e.info.map_id == 3010)
        .unwrap();
    let mut set = h3_map::disc::open_set(image, &entry.info.scenario).unwrap();
    let mission = source::read_mission(&mut set.main, &entry).unwrap();
    let map = &set.main;
    let route = source::scripts::sierra_117_scripts(map, &mission)
        .unwrap()
        .jungle_route(map, &mission)
        .unwrap();
    let opening = source::squads::read(map, &mission).unwrap();
    let jungle = source::squads::read_jungle_walk(map, &mission).unwrap();
    let camp = source::squads::read_grunt_camp(map, &mission).unwrap();
    let path = source::squads::read_path_a(map, &mission).unwrap();
    let station = source::squads::read_substation(map, &mission).unwrap();
    let prior = combine_grunt_camp(&combine_ground(&opening, &jungle).unwrap(), &camp).unwrap();
    assert!(combine_substation(&prior, &station).is_err());
    let path = combine_path_a(&prior, &path).unwrap();
    let station = combine_substation(&path, &station).unwrap();
    let next = source::squads::read_path_b(map, &mission).unwrap();
    assert!(combine_path_b(&path, &next).is_err());
    let all = combine_path_b(&station, &next).unwrap();
    let mut wrong = next.clone();
    wrong.squads[4].fireteams[0].starts.swap(0, 1);
    assert!(combine_path_b(&station, &wrong).is_err());
    let (mut c, _) = fixture();
    let b = write(&mut c, &all, &required(&all).unwrap()).unwrap();
    assert!(b.has_substation() && b.has_path_b());
    let (count, rows) = child(&c.root, 0x160);
    assert_eq!(count, 81);
    for (id, low, high) in [(98, 67, 68), (99, 69, 70), (105, 76, 77)] {
        assert_eq!(b.starting_location((id, 0, 0)), Some((low, 0)));
        assert_eq!(b.starting_location((id, 0, 1)), Some((high, 0)));
        let (1, lo) = child(rows, low as u32 * 0x74 + 0x48) else { panic!("low start") };
        let (1, hi) = child(rows, high as u32 * 0x74 + 0x48) else { panic!("high start") };
        assert_ne!(half(lo, 0x22), half(hi, 0x22));
    }
    assert_eq!(b.starting_location((106, 0, 0)), Some((78, 0)));
    let names = ["tv_enc_path_b", "tv_pb_01", "tv_pb_02", "tv_pb_03",
        "tv_pb_04", "tv_pb_05", "tv_pb_06", "tv_pb_07"];
    let mut n = fade::Syntax::new();
    let (root, head) = n.typed_call(0, "begin", 4);
    let mut scripts = Block::zeroed(0x28);
    name32(&mut scripts, 0, "test_dispatch").unwrap();
    scripts.put_u16(0x22, 4).put_u32(0x24, fade::datum(root));
    let mut globals = Block::zeroed(0);
    path_b::schedule(&mut n, head, &mut scripts, &mut globals, &b, &route, &names).unwrap();
    let mut root = Block::zeroed(ROOT);
    fade::install(&mut root, n, scripts, globals);
    let scenario = fade::tests::decode(&root);
    let bytes = crate::tests::disc_halo2_executable();
    let exe = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    for difficulty in 0..=3 {
        let mut host = RecordingEngine::new(Policy::Neutral);
        host.keep = 2048;
        let mut vm = Vm::new(&scenario, &catalog, &image);
        vm.bindings
            .bind(468, Box::new(move |_, _| Ok(Cell::from_short(difficulty))));
        vm.bindings.bind(
            33,
            Box::new(|e, call| {
                let v = call.arguments[0].short();
                assert!((0..=7).contains(&v));
                Ok(Cell::from_bool(e.game_time() >= i32::from(v) * 40))
            }),
        );
        assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
        let mut controls = vec![];
        for tick in 0..=330 {
            host.time = tick;
            assert_eq!(vm.update(&mut host), Pass::Done);
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
            if host.counts.get(&588).copied().unwrap_or(0) as usize > controls.len() {
                controls.push(vm.global(0).unwrap().short());
            }
            if matches!(tick, 2 | 120) {
                let state = vm.export_state().encode();
                vm.import_state(VmState::decode(&state).unwrap()).unwrap();
            }
        }
        assert_eq!(controls, [0, 1, 3, 5, 7]);
        assert_eq!(vm.global(1).unwrap().short(), 0);
        assert_eq!(vm.global(2).unwrap().short(), 0);
        let mut picks: Vec<_> = host.log.iter().filter(|c| c.index == 290)
            .map(|c| c.arguments[0]).collect();
        let before = picks.len();
        picks.sort_unstable();
        picks.dedup();
        assert_eq!(picks.len(), before);
        let first = picks.partition_point(|&i| i < 73);
        assert_eq!(first, [1, 1, 3, 5][difficulty as usize]);
        if difficulty < 2 {
            assert!((3..=4).contains(&(before - first)));
            assert!(picks.iter().all(|&i| matches!(i, 66 | 67 | 69 | 71..=76 | 79 | 80)));
        } else {
            assert_eq!(before - first, if difficulty == 2 { 5 } else { 6 });
            assert!(picks.iter().all(|&i| matches!(i, 63..=66 | 68 | 70..=75 | 77..=80)));
        }
    }
}

#[test]
#[ignore = "reads Sierra 117 on the Halo 3 disc ($H3_ISO) and the Halo 2 executable"]
fn disc_brute_ambush_overlapping_gates_and_transition_b() {
    use super::super::fade;
    use h3_map::campaign as source;
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};
    let iso = crate::tests::iso_path().expect("set H3_ISO");
    let image = || std::fs::File::open(&iso).map(std::io::BufReader::new);
    let entry = source::inventory(image().unwrap()).unwrap().into_iter()
        .find(|e| e.info.map_id == 3010).unwrap();
    let mut set = h3_map::disc::open_set(image, &entry.info.scenario).unwrap();
    let mission = source::read_mission(&mut set.main, &entry).unwrap();
    let map = &set.main;
    let route = source::scripts::sierra_117_scripts(map, &mission).unwrap()
        .jungle_route(map, &mission).unwrap();
    let opening = source::squads::read(map, &mission).unwrap();
    let jungle = source::squads::read_jungle_walk(map, &mission).unwrap();
    let camp = source::squads::read_grunt_camp(map, &mission).unwrap();
    let path = source::squads::read_path_a(map, &mission).unwrap();
    let station = source::squads::read_substation(map, &mission).unwrap();
    let prior = combine_grunt_camp(&combine_ground(&opening, &jungle).unwrap(), &camp).unwrap();
    let path = combine_path_a(&prior, &path).unwrap();
    let station = combine_substation(&path, &station).unwrap();
    let next = source::squads::read_path_b(map, &mission).unwrap();
    let path = combine_path_b(&station, &next).unwrap();
    let mut wave = source::squads::read_ambush(map, &mission).unwrap();
    assert!(combine_ambush(&station, &wave).is_err());
    let all = combine_ambush(&path, &wave).unwrap();
    wave.squads[0].fireteams[0].starts[0].place_on = 3;
    assert!(combine_ambush(&path, &wave).is_err());
    let (mut c, _) = fixture();
    let b = write(&mut c, &all, &required(&all).unwrap()).unwrap();
    assert!(b.has_ambush() && b.has_path_b());
    let (count, rows) = child(&c.root, 0x160);
    assert_eq!(count, 103);
    assert_eq!(b.starting_location((117, 0, 0)), Some((81, 0)));
    assert_eq!(b.starting_location((117, 0, 1)), Some((82, 1)));
    assert_eq!(child(rows, 82 * 0x74 + 0x48).0, 2);
    assert_eq!(b.starting_location((125, 0, 1)), Some((95, 0)));
    let names = ["tv_enc_brute_ambush", "tv_ba_01", "tv_ba_01_02", "tv_ba_02_03_04",
        "tv_ba_02_03_04_05", "tv_ba_03", "tv_ba_03_04_05a", "tv_ba_03_04_05b",
        "tv_ba_03_04_05c", "tv_tb_01", "tv_tb_02", "tv_tb_03", "tv_tb_04"];
    let mut n = fade::Syntax::new();
    let (root, head) = n.typed_call(0, "begin", 4);
    let mut scripts = Block::zeroed(0x28);
    name32(&mut scripts, 0, "test_dispatch").unwrap();
    scripts.put_u16(0x22, 4).put_u32(0x24, fade::datum(root));
    let mut globals = Block::zeroed(0);
    ambush::schedule(&mut n, head, &mut scripts, &mut globals, &b, &route, &names).unwrap();
    let mut root = Block::zeroed(ROOT);
    fade::install(&mut root, n, scripts, globals);
    let scenario = fade::tests::decode(&root);
    let bytes = crate::tests::disc_halo2_executable();
    let exe = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    for difficulty in 0..=3 {
        let mut host = RecordingEngine::new(Policy::Neutral);
        host.keep = 2048;
        let mut vm = Vm::new(&scenario, &catalog, &image);
        vm.bindings.bind(468, Box::new(move |_, _| Ok(Cell::from_short(difficulty))));
        vm.bindings.bind(33, Box::new(move |e, call| {
            let v = call.arguments[0].short();
            // Replay both routes. The second reaches the last four controls
            // together through the shared 02_03_04_05 trigger.
            let t = e.game_time();
            let inside = if difficulty % 2 == 0 {
                matches!((v, t), (0, _) | (1, 20..=44) | (2, 50..=74) | (5, 80..=104)
                    | (3, 110..=134) | (8, 140..=164))
            } else {
                matches!((v, t), (0, _) | (2, 20..=44) | (4, 50..=164))
            };
            Ok(Cell::from_bool(inside || (v >= 9 && t >= 170 + 20 * i32::from(v - 9))))
        }));
        assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
        for tick in 0..=260 {
            host.time = tick;
            assert_eq!(vm.update(&mut host), Pass::Done);
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
            if matches!(tick, 2 | 67 | 193) {
                let state = vm.export_state().encode();
                vm.import_state(VmState::decode(&state).unwrap()).unwrap();
            }
            if tick == 70 {
                assert_eq!(vm.global(0).unwrap().short(), if difficulty % 2 == 0 { 2 } else { 5 });
                assert_eq!(vm.global(1).unwrap().short(), 0);
                assert_eq!(vm.global(2).unwrap().0 & 1, 1);
            }
        }
        assert_eq!(vm.global(0).unwrap().short(), 5);
        assert_eq!(vm.global(1).unwrap().short(), 4);
        assert_eq!(vm.global(3).unwrap().short(), 0);
        assert_eq!(host.counts.get(&588).copied(), Some(8));
        let picks: Vec<_> = host.log.iter().filter(|c| c.index == 290)
            .map(|c| c.arguments[0]).collect();
        let initial: &[u32] = if difficulty < 2 {
            &[81, 83, 90, 91]
        } else {
            &[82, 83, 85, 86, 88, 89, 90, 92]
        };
        assert!(picks.starts_with(initial), "{picks:?}");
        let pool = &picks[initial.len()..];
        assert_eq!(pool.len(), [2, 2, 4, 6][difficulty as usize]);
        assert_eq!(pool.iter().collect::<BTreeSet<_>>().len(), pool.len());
        for &id in pool {
            assert!((93..=102).contains(&id));
            assert!(!matches!((difficulty, id), (0 | 1, 95 | 97) | (2 | 3, 94 | 96)));
        }
    }
}

#[test]
fn arbiter_squad_is_solo_only_and_marines_stop_after_two_players() {
    assert!(placed(Condition::Always, 4));
    assert!(placed(Condition::NormalOrLower, 4));
    assert!(placed(Condition::HeroicOrHigher, 4));
    assert!(placed(Condition::Solo, 1));
    assert!(!placed(Condition::Solo, 2));
    assert!(placed(Condition::AtMostPlayers(2), 2));
    assert!(!placed(Condition::AtMostPlayers(2), 3));
}
