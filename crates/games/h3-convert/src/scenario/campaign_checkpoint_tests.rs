use super::super::fade::datum;
use super::*;
use hs::Scenario;
use map::build::Block;

// Exercise a sibling chain with an existing statement before the waits.
// Only the fixture defines a script. It is dormant until explicitly woken.
fn encounter(body: impl FnOnce(&mut Syntax, usize) -> usize) -> Scenario {
    encounter_with_tail(21, body)
}

fn encounter_with_tail(opcode: u16, body: impl FnOnce(&mut Syntax, usize) -> usize) -> Scenario {
    let mut nodes = Syntax::new();
    let mut globals = Block::zeroed(5 * 40);
    for (i, (name, ty)) in [
        ("pitch", 7),
        ("debug", 5),
        ("g_cc_obj_control", 7),
        ("g_jw_obj_control", 7),
        ("g_gc_obj_control", 7),
    ]
    .into_iter()
    .enumerate()
    {
        let init = nodes.push(ty, ty, 9, u32::MAX, 0);
        super::super::name32(&mut globals, i * 40, name).unwrap();
        globals
            .put_u16(i * 40 + 32, ty)
            .put_u32(i * 40 + 36, datum(init));
    }
    let (begin, head) = nodes.typed_call(0, "begin", 4);
    let earlier = nodes.push(4, 4, 9, u32::MAX, 0);
    nodes.link(head, earlier);
    let tail = body(&mut nodes, earlier);
    let mut script = Block::zeroed(40);
    super::super::name32(&mut script, 0, "enc_chief_crater").unwrap();
    script
        .put_u16(32, 1)
        .put_u16(34, 4)
        .put_u32(36, datum(begin));

    let mut root = Block::zeroed(0x3e0);
    for (at, stride, bytes) in [
        (0x1b0, 1, nodes.1),
        (0x1b8, 40, script.bytes),
        (0x1c0, 40, globals.bytes),
        (0x238, 20, nodes.0.bytes),
    ] {
        let address = root.bytes.len().next_multiple_of(4);
        root.bytes.resize(address, 0);
        root.put_u32(at, (bytes.len() / stride) as u32)
            .put_u32(at + 4, address as u32);
        root.bytes.extend_from_slice(&bytes);
    }
    let scenario = Scenario::decode(&root.bytes, 0).unwrap();
    let last = scenario.node(hs::Datum(datum(tail))).unwrap();
    assert_eq!((last.opcode(), last.next()), (opcode, hs::Datum::NULL));
    assert_eq!(
        scenario.reachable(scenario.roots()).unwrap().len(),
        scenario.nodes().len()
    );
    scenario
}

fn args<'a>(s: &'a Scenario, call: &hs::Node) -> Vec<&'a hs::Node> {
    let mut next = s.node(hs::Datum(call.data())).unwrap().next();
    let mut rows = Vec::new();
    while next != hs::Datum::NULL {
        let node = s.node(next).unwrap();
        rows.push(node);
        next = node.next();
    }
    rows
}

#[test]
fn checkpoint_preserves_siblings_operands_periods_and_global_slots() {
    let s = encounter(|nodes, previous| {
        emit(
            nodes,
            previous,
            Checkpoint {
                before: Gate {
                    name: "entry",
                    volume: 11,
                    period: 7,
                },
                message: "diagnostic",
                control: 6,
                resume: Gate {
                    name: "exit",
                    volume: 3,
                    period: 2,
                },
            },
        )
    });
    let body = args(&s, s.node(s.scripts()[0].root()).unwrap());
    assert_eq!(
        body.iter().map(|n| n.opcode()).collect::<Vec<_>>(),
        [4, 21, 2, 4, 588, 21]
    );
    for (i, index, period) in [(1, 11, 7), (5, 3, 2)] {
        let poll = args(&s, body[i]);
        assert_eq!((poll[0].opcode(), poll[1].data()), (33, period));
        let test = args(&s, poll[0]);
        assert_eq!(
            (test[0].data(), test[1].opcode(), test[1].value_type()),
            (index, 28, 31)
        );
    }
    let branch = args(&s, body[2]);
    assert!(branch[0].global());
    assert_eq!((branch[0].data(), branch[1].opcode()), (1, 27));
    let msg = args(&s, branch[1])[0];
    assert_eq!(s.string(msg.string_offset()).unwrap(), "diagnostic");
    assert_eq!(msg.string_offset(), msg.data());
    let set = args(&s, body[3]);
    assert!(set[0].global());
    assert_eq!((set[0].opcode(), set[0].value_type()), (u16::MAX, 7));
    assert_eq!((set[0].data(), set[1].data()), (2, 6));
    assert!(args(&s, body[4]).is_empty());
}

#[test]
#[ignore = "uses the owner's Halo 3 and Halo 2 discs"]
fn disc_crater_save_waits_for_players_and_vm_restore_resumes_on_the_second_volume() {
    use crate::campaign_scripts::lower;
    use h3_map::campaign;
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Pass, Vm, VmImage, VmState};
    let path = crate::tests::iso_path().expect("set H3_ISO");
    let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
    let entry = campaign::inventory(open().unwrap())
        .unwrap()
        .into_iter()
        .find(|m| m.info.map_id == 3010)
        .unwrap();
    let mut set = h3_map::disc::open_set(open, &entry.info.scenario).unwrap();
    let mission = campaign::read_mission(&mut set.main, &entry).unwrap();
    let source = campaign::scripts::sierra_117_scripts(&set.main, &mission).unwrap();
    // A missing or ambiguous continuation cannot leave a save in the chain.
    for triggers in [&["tv_cc_01"][..], &["tv_cc_01", "tv_cc_02", "tv_cc_02"][..]] {
        let mut unused = Syntax::new();
        let (_, head) = unused.typed_call(0, "begin", 4);
        let prior = (unused.0.bytes.clone(), unused.1.clone());
        assert!(append(&mut unused, head, &lower(&source, triggers)).is_err());
        assert_eq!(prior, (unused.0.bytes, unused.1));
    }
    let bound = lower(&source, &["tv_cc_02", "other", "tv_cc_01"]);
    let scenario = encounter(|nodes, previous| append(nodes, previous, &bound).unwrap());
    let bytes = crate::tests::disc_halo2_executable();
    let xbe = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&xbe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    for (index, evaluator) in [
        (2, 0x207ef0),
        (4, 0x208070),
        (21, 0x2089b0),
        (27, 0x2ab6c0),
        (28, 0x2a0d10),
        (33, 0x2a0ec0),
        (588, 0x2a9c30),
    ] {
        assert_eq!(catalog.function(index).unwrap().evaluate(), evaluator);
    }
    let image = VmImage::from_xbe(&xbe, &catalog).unwrap();
    let mut vm = Vm::new(&scenario, &catalog, &image);
    let mut host = RecordingEngine::new(Policy::Neutral);
    host.keep = 100;
    assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
    assert!(vm.wake_script(0).unwrap());
    let tick = |vm: &mut Vm<'_>, host: &mut RecordingEngine| {
        host.time += 1;
        assert_eq!(vm.update(host), Pass::Done);
        assert!(vm.faults().is_empty(), "{:?}", vm.faults());
    };
    for _ in 0..5 {
        tick(&mut vm, &mut host);
    }
    assert_eq!(vm.global(2).unwrap().short(), 0);
    assert!(!host.counts.contains_key(&588));
    assert!(host.counts[&33] > 1);
    assert_eq!(host.counts[&28], host.counts[&33]);
    assert!(
        host.log
            .iter()
            .filter(|c| c.index == 33)
            .all(|c| c.arguments[0] == 2)
    );
    host.policy = Policy::Truthy;
    tick(&mut vm, &mut host);
    assert_eq!(host.counts[&588], 1);
    assert_eq!(vm.global(2).unwrap().short(), 1);

    // This is a VM snapshot at the end of the request tick. The game's
    // actual checkpoint acceptance and slot selection are runtime concerns.
    let bytes = vm.export_state().encode();
    let mut restored = Vm::new(&scenario, &catalog, &image);
    restored
        .import_state(VmState::decode(&bytes).unwrap())
        .unwrap();
    host.policy = Policy::Neutral;
    host.log.clear();
    for _ in 0..5 {
        tick(&mut restored, &mut host);
    }
    assert_eq!(restored.global(2).unwrap().short(), 1);
    let polls: Vec<_> = host.log.iter().filter(|c| c.index == 33).collect();
    assert!(polls.len() > 1 && polls.iter().all(|c| c.arguments[0] == 0));
    assert_eq!(host.counts[&588], 1);
}

fn jungle_steps() -> Vec<JungleObjective> {
    [
        vec![("tv_jw_04", 42)],
        vec![("tv_jw_05", 43)],
        vec![("tv_jw_06a", 44), ("tv_jw_06b", 151)],
        vec![("tv_jw_07", 45)],
        vec![("tv_jw_08", 46)],
    ]
    .into_iter()
    .enumerate()
    .map(|(i, names)| JungleObjective {
        expression: h3_map::TagId::new(i as u16, 2),
        volumes: names
            .into_iter()
            .map(|(name, row)| (name.to_owned(), row))
            .collect(),
        interval: (i != 1).then_some(1),
        value: 4 + i as i16,
        save: matches!(i, 0 | 2 | 3),
    })
    .collect()
}

const DESTINATION: [&str; 6] = [
    "tv_jw_06b",
    "tv_jw_07",
    "tv_jw_08",
    "tv_jw_04",
    "tv_jw_06a",
    "tv_jw_05",
];

#[test]
fn jungle_walk_after_placements_uses_destination_volumes_and_authored_save_order() {
    let steps = jungle_steps();
    let s = encounter_with_tail(4, |nodes, previous| {
        after_placements(nodes, previous, &DESTINATION, &steps).unwrap()
    });
    let body = args(&s, s.node(s.scripts()[0].root()).unwrap());
    assert_eq!(
        body.iter().map(|n| n.opcode()).collect::<Vec<_>>(),
        [4, 19, 21, 4, 588, 21, 4, 21, 4, 588, 21, 4, 588, 21, 4]
    );
    assert_eq!(args(&s, body[1])[0].data(), 1);
    for (step, i) in [2, 5, 7, 10, 13].into_iter().enumerate() {
        let wait = args(&s, body[i]);
        if step == 1 {
            assert_eq!(wait.len(), 1, "05 retains the engine's default interval");
        } else {
            assert_eq!((wait.len(), wait[1].data()), (2, 1));
        }
        let conditions = if step == 2 {
            assert_eq!(wait[0].opcode(), 6);
            args(&s, wait[0])
        } else {
            vec![wait[0]]
        };
        assert_eq!(conditions.len(), steps[step].volumes.len());
        for (test, (name, _)) in conditions.iter().zip(&steps[step].volumes) {
            let operands = args(&s, test);
            assert_eq!((test.opcode(), operands[1].opcode()), (33, 28));
            assert_eq!(DESTINATION[operands[0].data() as usize], name.as_str());
        }
        let assignment = args(&s, body[i + 1]);
        assert_eq!(
            (assignment[0].data(), assignment[1].data()),
            (3, 4 + step as u32)
        );
    }
}

#[test]
fn jungle_walk_ambiguous_alternate_or_changed_wait_leaves_the_chain_untouched() {
    let mut nodes = Syntax::new();
    let (_, head) = nodes.typed_call(0, "begin", 4);
    let before = (nodes.0.clone(), nodes.1.clone());
    let mut steps = jungle_steps();
    assert!(after_placements(&mut nodes, head, &DESTINATION[1..], &steps).is_err());
    let mut names = DESTINATION.to_vec();
    names.push("tv_jw_06b");
    assert!(after_placements(&mut nodes, head, &names, &steps).is_err());
    steps[1].interval = Some(1);
    assert!(after_placements(&mut nodes, head, &DESTINATION, &steps).is_err());
    assert_eq!(before, (nodes.0, nodes.1));
}

#[test]
#[ignore = "uses the Halo 3 and Halo 2 discs"]
fn disc_grunt_camp_branches_save_each_control_once() {
    use h3_map::campaign;
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage};

    let path = crate::tests::iso_path().expect("set H3_ISO");
    let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
    let entry = campaign::inventory(open().unwrap()).unwrap().into_iter()
        .find(|m| m.info.map_id == 3010).unwrap();
    let mut set = h3_map::disc::open_set(open, &entry.info.scenario).unwrap();
    let mission = campaign::read_mission(&mut set.main, &entry).unwrap();
    let source = campaign::scripts::sierra_117_scripts(&set.main, &mission).unwrap();
    let camp = source.jungle_route(&set.main, &mission).unwrap().camp;
    // Destination indices differ from every disc operand.
    let volumes = [
        "other", "tv_gc_ini_01", "tv_gc_01", "tv_gc_02", "tv_gc_03", "tv_gc_04",
        "tv_gc_05", "tv_gc_06a", "tv_gc_06b", "tv_gc_06c", "tv_gc_07a", "tv_gc_07b",
    ];
    let scenario = encounter_with_tail(588, |n, head| {
        camp::continue_camp(n, head, &volumes, &camp, 12).unwrap()
    });
    let bytes = crate::tests::disc_halo2_executable();
    let xbe = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&xbe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    assert_eq!(catalog.function(352).unwrap().evaluate(), 0x2a61b0);
    let image = VmImage::from_xbe(&xbe, &catalog).unwrap();
    for (alarm, arm, ledge) in [(false, 0, 7), (true, 1, 8), (false, 1, 9)] {
        let mut vm = Vm::new(&scenario, &catalog, &image);
        let mut host = RecordingEngine::new(Policy::Neutral);
        vm.bindings.bind(33, Box::new(move |e, call| {
            let v = call.arguments[0].short();
            let t = e.game_time();
            Ok(Cell::from_bool(match v {
                1 => true,
                2 => !alarm && t >= 10,
                3 | 4 => v == 3 + arm && t >= 20,
                5 | 6 => v == 5 + arm && t >= 30,
                7..=9 => v == ledge && t >= 40,
                10 | 11 => v == 10 + arm && t >= 50,
                _ => panic!("unexpected destination trigger {v}"),
            }))
        }));
        vm.bindings.bind(352, Box::new(move |e, call| {
            assert_eq!(call.arguments[0].long(), 0x4000_000c);
            Ok(Cell::from_short(if alarm && e.game_time() >= 10 { 4 } else { 3 }))
        }));
        assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
        assert!(vm.wake_script(0).unwrap());
        let mut controls = Vec::new();
        for time in 1..=70 {
            host.time = time;
            assert_eq!(vm.update(&mut host), Pass::Done);
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
            if host.counts.get(&588).copied().unwrap_or(0) as usize > controls.len() {
                controls.push(vm.global(camp::SLOT as usize).unwrap().short());
            }
        }
        assert_eq!(host.counts[&588], 5);
        assert_eq!(controls, [1, 2 + arm, 4 + arm, 6, 7]);
    }
}
