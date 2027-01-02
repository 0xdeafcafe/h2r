//! Cortana. The mission dispatches Pelican Hill on a player volume while
//! the title, objective and Intro Halls can still be running.
use super::opening_threads::{
    append_scripts, entry_ready, first_objective, save, title_checkpoint, zero_shorts,
};
use super::{Block, Geometry, H3Map, Mission, Result, Switch, checkpoint, fade, trigger_names};
use crate::campaign_scripts::lower_body;
use h3_map::campaign::scripts::cortana::rescue::{Rescue, escape, read as read_rescue};
use h3_map::campaign::scripts::{Program, cortana::*};
use std::io::{Read, Seek};

const NAME_ROW: usize = map::scenario_layout::OBJECT_NAME_STRIDE as usize;

mod rescue;

pub(super) fn write<R: Read + Seek>(
    root: &mut Block,
    refs: &mut h1_store::Refs,
    map: &H3Map<R>,
    mission: &Mission,
    pitch: i16,
    steps: &[(&Switch, &Geometry)],
    return_slot: Option<u16>,
) -> Result<()> {
    let program = Program::read(&mission.scenario.root)?;
    let plan = intro_halls(map, mission, &program)?;
    let linked = entry_ready(root, &plan.switch, steps)?;
    let switches: Vec<_> = steps.iter().map(|&(step, _)| step).collect();
    let onward = outbound(map, mission, &program, &switches)?;
    if (steps.len() > 4) != return_slot.is_some() {
        return Err(super::invalid("missing Cortana bridge slot"));
    }
    let handoff = if onward.last().is_some_and(|e| e.name == "enc_inner_sanctum") {
        let mut rescue = read_rescue(map, mission, &program)?;
        if steps.len() == 6 {
            rescue.escape = Some(escape::read(map, mission, &program)?);
        }
        // The names the conversion added stand after the source's, and the
        // reactor's own come after those.
        let names = super::opening_threads::table(root, map::scenario_layout::OBJECT_NAMES, NAME_ROW)?.len() / NAME_ROW;
        rescue.reactor.names = rescue.reactor.names.max(names);
        rescue::bind(root, refs, &rescue)?;
        Some(rescue)
    } else {
        None
    };
    link(
        root,
        &program,
        pitch,
        &plan,
        linked,
        &onward,
        handoff.as_ref().map(|s| (s, return_slot)),
    )
}

fn link(
    root: &mut Block,
    program: &Program,
    pitch: i16,
    plan: &IntroHalls,
    linked: bool,
    onward: &[Encounter],
    rescue: Option<(&Rescue, Option<u16>)>,
) -> Result<()> {
    let [mission, insertion, title, offer, halls, hill] = THREADS;
    let [index, ih, ph] = GLOBALS;
    let names = trigger_names(root)?;
    let timing = fade::handoff(&lower_body(&program.scripts[plan.handoff].root, &[]))?;
    let (mut nodes, mut scripts, mut globals, release) =
        fade::visual_with_tail(pitch, &timing, insertion)?;
    scripts.put_u16(0x20, 1);
    zero_shorts(
        &mut nodes,
        &mut globals,
        &GLOBALS[..if linked { 3 } else { 2 }],
    )?;

    // The direct start installs the authored player flags and pitch. The
    // source start call returns only after the fade and both display wakes.
    let (startup, players) = fade::player_gate(&mut nodes, &plan.alliances)?;
    let (clear, _) = nodes.typed_call(750, "objectives_clear", 4);
    nodes.link(players, clear);
    let inserted = checkpoint::objective(&mut nodes, clear, index, 1, 1, false);
    fade::wake(&mut nodes, inserted, insertion, 0);
    let display = fade::wake(&mut nodes, release, title, 1);
    let prompt = fade::wake(&mut nodes, display, offer, 2);
    let dispatched = fade::wake(&mut nodes, prompt, halls, 3);

    let (show_title, tail) = nodes.typed_call(0, "begin", 4);
    title_checkpoint(&mut nodes, tail, &plan.title_waits);
    let objective = first_objective(&mut nodes, plan.objective_delay);

    let (intro, head) = nodes.typed_call(0, "begin", 4);
    let entry = save(&mut nodes, head);
    checkpoint::objectives(&mut nodes, entry, &plan.halls, ih, 2, &names, None)?;
    let mut definitions = vec![
        (title, 1, show_title),
        (offer, 1, objective),
        (halls, 1, intro),
        (mission, 0, startup),
    ];
    if linked {
        // There is no zone predicate in this wait. H2's collision partitions
        // are independent of both the dispatch and the encounter counters.
        let enter = checkpoint::volume_wait(&mut nodes, dispatched, &names, ENTRY, &plan.enter)?;
        let mut tail = fade::wake(&mut nodes, enter, hill, 5);
        let (pelican, head) = nodes.typed_call(0, "begin", 4);
        let request = save(&mut nodes, head);
        checkpoint::objectives(&mut nodes, request, &plan.hill, ph, 3, &names, None)?;
        definitions.push((hill, 1, pelican));

        // The Prisoner encounter writes Hall D's control even if a prefix
        // ends before that thread. Allocate all referenced counters.
        let counters = onward
            .iter()
            .flat_map(|e| &e.gates)
            .map(|gate| gate.counter + 1)
            .max()
            .unwrap_or(0);
        zero_shorts(&mut nodes, &mut globals, &CONTROLS[..counters])?;
        for encounter in onward {
            let entry = checkpoint::volume_wait(
                &mut nodes,
                tail,
                &names,
                &encounter.trigger,
                &encounter.enter,
            )?;
            // Slot zero is the insertion; definitions start at slot one.
            tail = fade::wake(
                &mut nodes,
                entry,
                encounter.name,
                definitions.len() as u32 + 1,
            );
            let (thread, head) = nodes.typed_call(0, "begin", 4);
            definitions.push((encounter.name, 1, thread));
            let mut cursor = save(&mut nodes, head);
            if encounter.name == "enc_inner_sanctum" {
                let (src, return_slot) =
                    rescue.ok_or_else(|| super::invalid("missing Cortana rescue"))?;
                cursor = rescue::append(
                    &mut nodes,
                    &mut globals,
                    &mut definitions,
                    cursor,
                    tail,
                    src,
                    return_slot,
                    &timing,
                    &plan.title_waits,
                    &names,
                )?;
            }
            for gate in &encounter.gates {
                cursor = checkpoint::objectives(
                    &mut nodes,
                    cursor,
                    std::slice::from_ref(&gate.objective),
                    CONTROLS[gate.counter],
                    4 + gate.counter as u32,
                    &names,
                    None,
                )?;
            }
        }
    }
    append_scripts(&mut scripts, definitions)?;
    fade::install(root, nodes, scripts, globals);
    Ok(())
}

#[cfg(test)]
pub(super) fn check<R: Read + Seek>(root: &Block, map: &H3Map<R>, mission: &Mission, pitch: i16) {
    let mut program = Program::read(&mission.scenario.root).unwrap();
    let plan = intro_halls(map, mission, &program).unwrap();
    assert_eq!(plan.alliances, [[1, 2], [1, 3], [2, 3]]);
    assert_eq!(plan.objective_delay, 270);
    assert_eq!(plan.title_waits, [vec![30, 1, 1, 10], vec![110, 15]]);
    assert!(plan.switch.prepare.iter().map(|e| e.volume).eq([0, 166]));
    assert!(plan.switch.commit.iter().map(|e| e.volume).eq([1, 2, 3]));
    assert_eq!(plan.enter.volume, 20);
    assert_eq!(plan.halls[0].alternative.as_ref().unwrap().1.volume, 152);
    assert_eq!(plan.hill[0].alternative.as_ref().unwrap().1.volume, 22);
    let bytes = crate::tests::disc_halo2_executable();
    verify(root, pitch, false, false, 1, &bytes);
    // Exercise destination bytecode independently of the geometry fixture.
    let mut linked = root.clone();
    link(&mut linked, &program, pitch, &plan, true, &[], None).unwrap();
    for alternate in [false, true] {
        verify(&linked, pitch, true, alternate, 1, &bytes);
    }
    let route = program.mission_route(map, mission).unwrap();
    let steps: Vec<_> = (0..6)
        .map(|i| route.automatic_switch(mission, i, i + 1).unwrap())
        .collect();
    let mut switches: Vec<_> = steps.iter().collect();
    let onward = outbound(map, mission, &program, &switches).unwrap();
    assert_eq!(onward.len(), 7);
    assert!(
        onward
            .iter()
            .map(|e| e.enter.volume)
            .eq([30, 37, 42, 48, 52, 55, 67])
    );
    assert_eq!(onward.iter().map(|e| e.gates.len()).sum::<usize>(), 29);
    assert_eq!(onward[3].gates[3].counter, 4);
    assert_eq!(
        onward[5].gates[2]
            .objective
            .alternative
            .as_ref()
            .unwrap()
            .1
            .volume,
        62
    );
    let mut complete = root.clone();
    let mut rescue = read_rescue(map, mission, &program).unwrap();
    assert_eq!(
        (rescue.prison, rescue.control, rescue.pylon),
        (141, 228, 229)
    );
    assert_eq!(rescue.flags, [[113, 114, 115, 116], [39, 40, 41, 42]]);
    assert_eq!(
        (rescue.interval, rescue.delay, rescue.enter.volume),
        (1, 20, 70)
    );
    // The opening-only conversion retains the names but lacks the objects.
    assert!(rescue::bind(&mut root.clone(), &mut h1_store::Refs::new(), &rescue).is_err());
    assert_eq!(rescue.reactor.delay, 210);
    assert_eq!(rescue.reactor.names, 235);
    let mut partial = complete.clone();
    link(
        &mut partial,
        &program,
        pitch,
        &plan,
        true,
        &onward,
        Some((&rescue, Some(9))),
    )
    .unwrap();
    let partial = fade::tests::decode(&partial);
    assert!(partial.script(escape::WIN).is_err());
    assert!(
        !partial
            .builtin_names()
            .unwrap()
            .values()
            .any(|name| name == "game_won")
    );
    let exit = escape::read(map, mission, &program).unwrap();
    assert!(exit.dispatch.iter().map(|w| w.volume).eq([78, 79, 83, 85]));
    assert!(exit.gates[0].iter().map(|o| o.gate.volume).eq([45, 44, 43]));
    assert!(
        exit.gates[1]
            .iter()
            .map(|o| o.gate.volume)
            .eq([177, 80, 81, 82])
    );
    assert_eq!((exit.board.volume, exit.board.interval), (93, 5));
    assert_eq!((exit.fade, exit.resume), ([10, 5, 30, 1], 5));
    rescue.escape = Some(exit);
    link(
        &mut complete,
        &program,
        pitch,
        &plan,
        true,
        &onward,
        Some((&rescue, Some(9))),
    )
    .unwrap();
    assert_eq!(fade::tests::decode(&complete).scripts().len(), 25);
    for (alternate, difficulty) in [(false, 1), (true, 2), (true, 3)] {
        verify(&complete, pitch, true, alternate, difficulty, &bytes);
    }
    assert_eq!(
        outbound(map, mission, &program, &switches[..2])
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        outbound(map, mission, &program, &switches[..3])
            .unwrap()
            .len(),
        4
    );
    switches.swap(1, 2);
    assert!(outbound(map, mission, &program, &switches).is_err());
    switches.swap(1, 2);
    let won = program
        .scripts
        .iter()
        .position(|s| s.name == escape::WIN)
        .unwrap();
    let target = &mut program.scripts[won].root.args[0].args[0].args[0].args[0];
    let inside = target.kind;
    target.kind = h3_map::campaign::scripts::Kind::Literal(0x005cffff);
    assert!(escape::read(map, mission, &program).is_err());
    program.scripts[won].root.args[0].args[0].args[0].args[0].kind = inside;
    let startup = program
        .scripts
        .iter()
        .position(|s| s.name == THREADS[0])
        .unwrap();
    let check = program.scripts[startup].root.args[37].args[0].args[0]
        .args
        .remove(0);
    assert!(escape::read(map, mission, &program).is_err());
    program.scripts[startup].root.args[37].args[0].args[0]
        .args
        .insert(0, check);
    assert!(escape::read(map, mission, &program).is_ok());
    let before = program
        .scripts
        .iter()
        .position(|s| s.name == "gs_return_zone_sets")
        .unwrap();
    program.scripts[before].root.args.swap(7, 9);
    assert!(outbound(map, mission, &program, &switches).is_err());
    program.scripts[before].root.args.swap(7, 9);
    assert_eq!(
        outbound(map, mission, &program, &switches[..5])
            .unwrap()
            .len(),
        7
    );
    let back = program
        .scripts
        .iter_mut()
        .find(|s| s.name == "enc_reactor_return")
        .unwrap();
    let third = back.root.args[43].args[0].args.pop().unwrap();
    assert!(read_rescue(map, mission, &program).is_err());
    let back = program
        .scripts
        .iter_mut()
        .find(|s| s.name == "enc_reactor_return")
        .unwrap();
    back.root.args[43].args[0].args.push(third);
    assert!(read_rescue(map, mission, &program).is_ok());
    let prison = program
        .scripts
        .iter_mut()
        .find(|s| s.name == "110_highcharity_cortana")
        .unwrap();
    let shield = &mut prison.root.args[0].args[0].args[1].args[0];
    shield.args[0].kind = h3_map::campaign::scripts::Kind::Literal(0xffff_ffff);
    assert!(read_rescue(map, mission, &program).is_err());
    let reactor = program
        .scripts
        .iter_mut()
        .find(|s| s.name == "enc_reactor")
        .unwrap();
    let either = reactor
        .root
        .args
        .iter_mut()
        .filter(|e| e.name.as_deref() == Some("sleep_until"))
        .nth(2)
        .unwrap();
    either.args[0].args.pop();
    assert!(outbound(map, mission, &program, &switches).is_err());
    let hill = program
        .scripts
        .iter_mut()
        .find(|s| s.name == THREADS[5])
        .unwrap();
    let first = hill
        .root
        .args
        .iter_mut()
        .find(|e| e.name.as_deref() == Some("sleep_until"))
        .unwrap();
    first.args[0].args.pop();
    assert!(intro_halls(map, mission, &program).is_err());
}

#[cfg(test)]
fn verify(root: &Block, pitch: i16, linked: bool, alternate: bool, difficulty: u32, bytes: &[u8]) {
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};
    let scenario = fade::tests::decode(root);
    let onward = scenario.script("enc_inner_sanctum").is_ok();
    assert_eq!(
        scenario.scripts().len(),
        if onward {
            25
        } else if linked {
            6
        } else {
            5
        }
    );
    assert_eq!(scenario.script("enc_reactor_return").is_ok(), onward);
    assert_eq!(scenario.script("enc_bridge_return").is_ok(), onward);
    assert_eq!(scenario.script(escape::WIN).is_ok(), onward);
    assert_eq!(
        scenario
            .builtin_names()
            .unwrap()
            .values()
            .any(|s| s.as_str() == "game_won"),
        onward
    );
    assert_eq!(scenario.script(THREADS[0]).unwrap().kind(), 0);
    assert_eq!(scenario.script(THREADS[5]).is_ok(), linked);
    assert!(
        !scenario
            .builtin_names()
            .unwrap()
            .values()
            .any(|s| matches!(s.as_str(), "structure_bsp_index" | "ai_place"))
    );
    let exe = xbe::Xbe::parse(bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    let mut host = RecordingEngine::new(Policy::Neutral);
    host.keep = 10000;
    let mut vm = Vm::new(&scenario, &catalog, &image);
    let bind = |vm: &mut Vm<'_>| {
        vm.bindings
            .bind(468, Box::new(move |_, _| Ok(Cell(difficulty))));
        vm.bindings.bind(
            259,
            Box::new(|e, c| {
                assert_eq!(c.arguments[0].0, 0xe5660002);
                Ok(Cell(if e.game_time() >= 1110 {
                    1f32.to_bits()
                } else {
                    0
                }))
            }),
        );
        vm.bindings.bind(
            257,
            Box::new(|e, _| {
                Ok(Cell(if e.game_time() >= 1190 {
                    1f32.to_bits()
                } else {
                    0
                }))
            }),
        );
        vm.bindings.bind(
            69,
            Box::new(|e, _| {
                let hp = match e.game_time() {
                    ..=1249 => -1f32,
                    1250..=1379 => 1.,
                    _ => 0.,
                };
                Ok(Cell(hp.to_bits()))
            }),
        );
        vm.bindings.bind(
            70,
            Box::new(|e, _| {
                let value = match e.game_time() {
                    ..=833 => -1f32,
                    834..=859 => 0.25,
                    _ => 0.,
                };
                Ok(Cell(value.to_bits()))
            }),
        );
        vm.bindings.bind(
            38,
            Box::new(move |e, _| {
                Ok(Cell::from_short(if e.game_time() < 10 {
                    0
                } else if alternate {
                    1
                } else {
                    4
                }))
            }),
        );
        vm.bindings.bind(
            33,
            Box::new(move |e, call| {
                let tick = e.game_time();
                Ok(Cell::from_bool(match call.arguments[0].short() {
                    146 => !alternate && tick >= 70,
                    152 => alternate && tick >= 70,
                    147 => tick >= 100,
                    148 => tick >= 210,
                    149 => tick >= 240,
                    150 => tick >= 260,
                    // Cross before the last Halls gates while both threads are live.
                    20 if linked => (125..140).contains(&tick),
                    21 if linked => !alternate && tick >= 150,
                    22 if linked => tick >= if alternate { 150 } else { 215 },
                    v @ 23..=29 if linked => tick >= 260 + i32::from(v - 23) * 20,
                    // The bridge can wake before the last Halls A/B gate.
                    30 if onward => (410..425).contains(&tick),
                    v @ 31..=36 if onward => tick >= 420 + i32::from(v - 31) * 15,
                    37 if onward => (432..443).contains(&tick),
                    165 if onward => tick >= 440,
                    v @ 38..=40 if onward => tick >= 455 + i32::from(v - 38) * 15,
                    167 if onward => tick >= 500,
                    42 if onward => tick >= 512,
                    v @ 43..=47 if onward => {
                        (tick >= 526 + i32::from(v - 43) * 10 && tick < 700)
                            || (v <= 45 && tick >= 1695 + i32::from(45 - v) * 15)
                    }
                    168 if onward => tick >= 581,
                    48 if onward => tick >= 600,
                    v @ 49..=51 if onward => tick >= 610 + i32::from(v - 49) * 10,
                    170 if onward => tick >= 640,
                    52 if onward => tick >= 650,
                    169 if onward => tick >= 665,
                    55 if onward => tick >= 680,
                    59 if onward => tick >= 691,
                    60 if onward => tick >= 702,
                    61 if onward => !alternate && tick >= 713,
                    62 if onward => tick >= if alternate { 713 } else { 743 },
                    63 if onward => tick >= 760,
                    64 if onward => tick >= 780,
                    67 if onward => tick >= 800,
                    173 if onward => tick >= 820,
                    13 if onward => !(840..1630).contains(&tick),
                    70 if onward => (811..851).contains(&tick) || tick >= 1030,
                    78 if onward => tick >= 1100,
                    // The first pulse is before reactor_blown. An early
                    // Pelican crossing cannot arm or satisfy extraction.
                    79 if onward => (1120..1290).contains(&tick) || tick >= 1740,
                    177 if onward => tick >= 1750,
                    v @ 80..=82 if onward => tick >= 1765 + i32::from(v - 80) * 25,
                    83 if onward => tick >= 1830,
                    85 if onward => tick >= 1850,
                    93 if onward => !(1800..1950).contains(&tick),
                    v => panic!("unexpected Cortana volume {v}"),
                }))
            }),
        );
    };
    bind(&mut vm);
    assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
    for tick in 0..=if onward { 2040 } else { 400 } {
        host.time = tick;
        assert_eq!(vm.update(&mut host), Pass::Done);
        assert!(vm.faults().is_empty(), "{:?}", vm.faults());
        match tick {
            9 => assert!(!host.counts.contains_key(&750)),
            30 => assert!(!host.counts.contains_key(&588)),
            60 => assert_eq!(host.counts.get(&588), Some(&1)),
            110 => {
                assert_eq!(vm.global(2).unwrap().short(), 2);
                assert_eq!(host.counts.get(&588), Some(&2));
            }
            185 => {
                if linked {
                    // Entering through 02 satisfies both the first OR and
                    // the separate second wait, each with its own save.
                    let hill = if alternate { 2 } else { 1 };
                    assert_eq!(vm.global(3).unwrap().short(), hill);
                    assert_eq!(host.counts.get(&588).copied(), Some(3 + hill as u64));
                }
                let state = vm.export_state().encode();
                vm = Vm::new(&scenario, &catalog, &image);
                vm.import_state(VmState::decode(&state).unwrap()).unwrap();
                bind(&mut vm);
            }
            295 => assert!(!host.counts.contains_key(&751)),
            460 if onward => {
                assert_eq!(vm.global(4).unwrap().short(), 3);
                assert_eq!(vm.global(5).unwrap().short(), 2);
            }
            645 if onward => {
                assert_eq!(vm.global(7).unwrap().short(), 3);
                assert_eq!(vm.global(8).unwrap().short(), 4);
            }
            725 if onward => {
                assert_eq!(vm.global(8).unwrap().short(), 1);
                assert_eq!(vm.global(9).unwrap().short(), if alternate { 4 } else { 3 });
                let state = vm.export_state().encode();
                vm = Vm::new(&scenario, &catalog, &image);
                vm.import_state(VmState::decode(&state).unwrap()).unwrap();
                bind(&mut vm);
            }
            830 | 855 if onward => {
                assert_eq!(host.counts.get(&588), Some(&48));
                assert!(!vm.global(11).unwrap().boolean());
                assert!(!vm.global(12).unwrap().boolean());
                assert!(!host.counts.contains_key(&52));
                assert!(!host.counts.contains_key(&105));
            }
            868 if onward => {
                assert!(vm.global(11).unwrap().boolean());
                assert!(!vm.global(12).unwrap().boolean());
                assert_eq!(host.counts.get(&52), Some(&1));
                let state = vm.export_state().encode();
                vm = Vm::new(&scenario, &catalog, &image);
                vm.import_state(VmState::decode(&state).unwrap()).unwrap();
                bind(&mut vm);
            }
            990 if onward => {
                assert!(vm.global(12).unwrap().boolean());
                assert_eq!(host.counts.get(&52), Some(&2));
                assert_eq!(host.counts.get(&752), Some(&1));
                assert_eq!(host.counts.get(&588), Some(&48));
                assert!(!host.counts.contains_key(&254));
                let flags = host
                    .log
                    .iter()
                    .filter(|c| c.index == 105)
                    .map(|c| c.arguments[1])
                    .collect::<Vec<_>>();
                assert_eq!(
                    flags,
                    if alternate {
                        vec![113, 39]
                    } else {
                        vec![113, 114, 115, 116, 39, 40, 41, 42]
                    }
                );
            }
            1050 if onward => {
                assert_eq!(host.counts.get(&588), Some(&49));
                assert_eq!(host.counts.get(&254), Some(&1));
            }
            1160 if onward => {
                assert!(!host.counts.contains_key(&46));
                assert_eq!(host.counts.get(&48), Some(&2));
            }
            1240 if onward => {
                let spawned = host
                    .log
                    .iter()
                    .filter(|c| c.index == 46)
                    .map(|c| c.arguments[0])
                    .collect::<Vec<_>>();
                let expected: [u32; 3] = match difficulty {
                    2 => [235, 236, 237],
                    3 => [238, 239, 240],
                    _ => [20, 22, 2],
                };
                assert_eq!(spawned, expected);
                assert!(!vm.global(13).unwrap().boolean());
            }
            1330 if onward => {
                assert!(!vm.global(13).unwrap().boolean());
                let state = vm.export_state().encode();
                vm = Vm::new(&scenario, &catalog, &image);
                vm.import_state(VmState::decode(&state).unwrap()).unwrap();
                bind(&mut vm);
            }
            1450 if onward => {
                assert!(!host.counts.contains_key(&508));
                assert!(vm.global(13).unwrap().boolean());
                assert_eq!(host.counts.get(&588), Some(&50));
                assert!(!host.counts.contains_key(&256));
            }
            1780 if onward => {
                assert_eq!(vm.global(14).unwrap().short(), 3);
                assert_eq!(vm.global(15).unwrap().short(), 2);
                assert_eq!(host.counts.get(&256), Some(&1));
            }
            1900 if onward => {
                assert_eq!(vm.global(15).unwrap().short(), 4);
                assert_eq!(host.counts.get(&256), Some(&2));
                assert_eq!(host.counts.get(&254), Some(&6));
                assert_eq!(host.counts.get(&588), Some(&61));
                assert_eq!(host.counts.get(&752), Some(&2));
                assert!(!host.counts.contains_key(&566));
                let state = vm.export_state().encode();
                vm = Vm::new(&scenario, &catalog, &image);
                vm.import_state(VmState::decode(&state).unwrap()).unwrap();
                bind(&mut vm);
            }
            1949 if onward => assert!(!host.counts.contains_key(&566)),
            1970 if onward => {
                assert_eq!(host.counts.get(&752), Some(&3));
                assert!(!host.counts.contains_key(&566));
            }
            2030 if onward => {
                assert_eq!(host.counts.get(&566), Some(&1));
                let end = host
                    .log
                    .iter()
                    .filter(|e| matches!(e.index, 752 | 298 | 555 | 449 | 566))
                    .map(|e| e.index)
                    .rev()
                    .take(6)
                    .collect::<Vec<_>>();
                assert_eq!(end, [566, 449, 555, 298, 449, 752]);
            }
            1680 if onward => {
                assert_eq!(host.counts.get(&508), Some(&1));
                assert_eq!(
                    host.log.iter().find(|c| c.index == 508).unwrap().arguments,
                    [9]
                );
                assert_eq!(host.counts.get(&256), Some(&1));
                assert_eq!(host.counts.get(&254), Some(&4));
                assert_eq!(host.counts.get(&752), Some(&2));
                assert_eq!(
                    host.log
                        .iter()
                        .rfind(|c| c.index == 751)
                        .unwrap()
                        .arguments,
                    [2]
                );
            }
            _ => {}
        }
    }
    assert_eq!(vm.global(0).unwrap().short(), pitch);
    assert_eq!(vm.global(1).unwrap().short(), 1);
    assert_eq!(vm.global(2).unwrap().short(), 5);
    assert_eq!(vm.global(3).map(|c| c.short()), linked.then_some(9));
    assert_eq!(
        host.counts.get(&588).copied(),
        Some(if onward {
            61
        } else if linked {
            14
        } else {
            4
        })
    );
    if onward {
        for (i, end) in [6, 5, 6, 3, 1, 6, 1].into_iter().enumerate() {
            assert_eq!(vm.global(4 + i).unwrap().short(), end, "{}", CONTROLS[i]);
        }
    }
    assert_eq!(host.counts.get(&309), Some(&3));
    for op in [750, 751, 474, 475, 555, 449, 552] {
        let calls = match op {
            750 => 1,
            474 | 449 if onward => 4,
            475 | 555 if onward => 3,
            _ if onward => 2,
            _ => 1,
        };
        assert_eq!(host.counts.get(&op).copied(), Some(calls), "{op}");
    }
    assert_eq!(host.counts.contains_key(&105), onward);
    assert_eq!(
        host.log.iter().find(|e| e.index == 751).unwrap().arguments,
        [0]
    );
    assert_eq!(
        host.log.iter().find(|e| e.index == 552).unwrap().arguments,
        [0, 0, 0, 15]
    );
}
