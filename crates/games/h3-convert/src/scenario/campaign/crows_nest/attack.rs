//! Three pilots, two independent flags. The outer Phantom owns both
//! full drops and only then releases the inner pilot for its trickle.
use super::super::{
    BSP, BSPS, Converted, FourCC, Game, Opening, invalid,
    opening_threads::{action, call, commits_installed, table},
    points, squads,
};
use super::*;
use fade::Syntax;
use h3_map::campaign::squads::{
    Group,
    ark_transport::{UNIT, hunters::CARGO},
    hangar::{self as source, *},
};
use std::collections::BTreeSet;
use tags::repo::TagKey;

const THREAD: u32 = 8;
const IDLE: u32 = 9;
const FLIGHT: u32 = 10;
const SIGNALS: [&str; 2] = [READY, RELEASE];

fn bad() -> crate::Error {
    invalid("unlinked Crow's Nest Hangar A aircraft or cargo")
}

/// Link the attack only when the exact three-section route, character
/// graph, weapons and Phantom have all been exported.
pub fn schedule_hangar<R: Read + Seek>(
    dst: &mut Converted,
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    written: &BTreeSet<TagKey>,
) -> Result<()> {
    let p = Program::read(&mission.scenario.root)?;
    let plan = command_center(map, mission, &p)?;
    let rows = table(&dst.root, 0x130, 14)?;
    if opening.zone_index != 0
        || opening.members != mission.zone_members(0)?
        || table(&dst.root, BSPS, BSP)?.len() != 3 * BSP
        || !commits_installed(rows, plan.switch.commit.iter().map(|v| v.volume))
        || !super::hangar::linked(rows, &plan.hangar)
    {
        return Err(bad());
    }
    let mut candidate = dst.clone();
    let bound = bind(
        &mut candidate,
        source::read(map, mission, &p, &plan.hangar)?,
        written,
    )?;
    link(
        &mut candidate.root,
        &p,
        opening.script_pitch,
        &plan,
        Reach::Hangar,
        Some(&bound),
    )?;
    *dst = candidate;
    Ok(())
}

pub(super) struct Link {
    ground: Vec<(i16, String)>,
    assault: u32,
    ships: [i16; 3],
    cargo: [(i16, u32); 3],
    commands: [Vec<Cue>; 3],
}

fn bind(dst: &mut Converted, mut src: Attack, written: &BTreeSet<TagKey>) -> Result<Link> {
    // Keep both quotas, then recover a single ai_actors operand for the
    // source call. The new child groups remain under the reinforcement
    // group. Loading that entire group would also scoop up prior drops.
    let mut split = [None; 3];
    let mut next = src
        .actors
        .groups
        .iter()
        .map(|g| g.index)
        .max()
        .ok_or_else(bad)?
        + 1;
    for (i, name) in [(0, "hangar_a_drop_a"), (2, "hangar_a_init_drop")] {
        let s = src
            .actors
            .squads
            .iter_mut()
            .find(|s| s.index == RIDERS[i].0)
            .ok_or_else(bad)?;
        if s.fireteams.len() != 2 || s.parent != 4 {
            return Err(bad());
        }
        src.actors.groups.push(Group {
            index: next,
            name: name.into(),
            parent: s.parent,
            objective: -1,
        });
        s.parent = i16::try_from(next).map_err(|_| bad())?;
        split[i] = Some(next);
        next += 1;
    }
    let rows = squads::write_hangar(dst, &src.actors, written)?;
    let group = |i| {
        rows.groups
            .get(&i)
            .map(|&v| 0x4000_0000 | v as u32)
            .ok_or_else(bad)
    };
    let ground = rows
        .placements
        .iter()
        .take(5)
        .map(|(row, s)| (*row, s.name.clone()))
        .collect();
    let mut ships = [0; 3];
    let mut cargo = [(0, 0); 3];
    for i in 0..3 {
        let (row, slot) = rows
            .starting_location((PILOTS[i].0, 0, 0))
            .ok_or_else(bad)?;
        if slot != 0 {
            return Err(bad());
        }
        ships[i] = row;
        let base = *rows.squads.get(&RIDERS[i].0).ok_or_else(bad)?;
        cargo[i] = (
            base,
            match split[i] {
                Some(id) => group(id)?,
                None => base as u32,
            },
        );
    }
    if dst.root.fixups.iter().any(|f| f.offset == 0x228) {
        return Err(bad());
    }
    points::append(
        &mut dst.root,
        [
            (SET[0], 2, src.points[0].iter().collect()),
            (SET[1], 2, src.points[1].iter().collect()),
        ],
    )?;
    let key = crate::structure::key(Game::Halo3.prefix(), FourCC(*b"vehi"), UNIT);
    let id = dst.refs.id(&key);
    let masks = CARGO
        .into_iter()
        .map(|(_, mask)| {
            let mut row = Block::zeroed(8);
            row.tag_id(0, id).put_u32(4, mask);
            row
        })
        .collect();
    crate::scenario::put_block(&mut dst.root, 0x228, 8, masks);
    Ok(Link {
        ground,
        assault: group(0)?,
        ships,
        cargo,
        commands: src.commands,
    })
}

fn atom(n: &mut Syntax, ty: u16, name: &str, value: u32) -> usize {
    let token = n.token(name);
    n.push(ty, ty, 9, token, value)
}
fn assign(n: &mut Syntax, tail: usize, i: usize, on: bool) -> usize {
    let token = n.token(SIGNALS[i]);
    let dst = n.push(u16::MAX, 5, 13, token, 4 + i as u32);
    let val = n.push(5, 5, 9, u32::MAX, u32::from(on));
    action(n, tail, 4, "set", &[dst, val])
}
fn wait(n: &mut Syntax, tail: usize, i: usize) -> usize {
    let token = n.token(SIGNALS[i]);
    let flag = n.push(5, 5, 13, token, 4 + i as u32);
    action(n, tail, 21, "sleep_until", &[flag])
}
fn point(n: &mut Syntax, set: usize, i: usize) -> usize {
    atom(
        n,
        28,
        &format!("{}/p{i}", SET[set]),
        (((set + 1) as u32) << 16) | i as u32,
    )
}
fn place(n: &mut Syntax, tail: usize, id: i16, name: &str) -> usize {
    let stmt = squads::place_count(n, id, name, None);
    n.link(tail, stmt);
    stmt
}

impl Link {
    pub(super) fn launch(&self, n: &mut Syntax, mut tail: usize) -> usize {
        for (id, name) in &self.ground {
            tail = place(n, tail, *id, name);
        }
        fade::wake(n, tail, ATTACK, THREAD)
    }
    fn pilot(&self, n: &mut Syntax, i: usize) -> usize {
        atom(
            n,
            19,
            &format!("{}/pilot", PILOTS[i].1),
            0xc000_0000 | ((self.ships[i] as u32) << 16),
        )
    }
    fn vehicle(&self, n: &mut Syntax, i: usize) -> usize {
        let pilot = self.pilot(n, i);
        call(
            n,
            340,
            "ai_vehicle_get_from_starting_location",
            50,
            &[pilot],
        )
    }
    fn run(&self, n: &mut Syntax, tail: usize, i: usize, idle: bool) -> usize {
        let who = if !idle && i == 0 {
            atom(n, 19, PILOTS[i].1, self.ships[i] as u32)
        } else {
            self.pilot(n, i)
        };
        let cmd = if idle {
            atom(n, 21, WAIT, IDLE)
        } else {
            atom(n, 21, PATH[i], FLIGHT + i as u32)
        };
        action(n, tail, 365, "cs_run_command_script", &[who, cmd])
    }
    fn power(&self, n: &mut Syntax, tail: usize, i: usize, on: bool) -> usize {
        let obj = self.vehicle(n, i);
        let val = n.push(5, 5, 9, u32::MAX, u32::from(on));
        action(n, tail, 64, "object_set_phantom_power", &[obj, val])
    }
    fn unload(&self, n: &mut Syntax, tail: usize, i: usize, mask: usize) -> usize {
        let obj = self.vehicle(n, i);
        let seat = atom(n, 12, CARGO[mask].0, 0x10000 | mask as u32);
        action(n, tail, 233, "vehicle_unload", &[obj, seat])
    }
    fn deliver(&self, n: &mut Syntax, tail: usize, i: usize, j: usize) -> usize {
        let (base, target) = self.cargo[j];
        let mut tail = place(n, tail, base, RIDERS[j].1);
        if j != 1 {
            tail = place(
                n,
                tail,
                base + 1,
                if j == 0 {
                    "hangar_a_drop_a_grunts"
                } else {
                    "hangar_a_init_drop_grunts"
                },
            );
        }
        let obj = self.vehicle(n, i);
        let seat = atom(n, 12, CARGO[0].0, 0x10000);
        let ai = atom(
            n,
            19,
            ["hangar_a_drop_a", RIDERS[1].1, "hangar_a_init_drop"][j],
            target,
        );
        let actors = call(n, 331, "ai_actors", 31, &[ai]);
        let load = action(n, tail, 232, "vehicle_load_magic", &[obj, seat, actors]);
        let pause = delay(n, load, 1);
        if j != 2 {
            return self.unload(n, pause, i, 0);
        }
        let mut tail = self.power(n, pause, i, true);
        for (k, t) in [15, 15, 60, 60].into_iter().enumerate() {
            let drop = self.unload(n, tail, i, k + 1);
            tail = delay(n, drop, t);
        }
        self.power(n, tail, i, false)
    }
    fn command(&self, n: &mut Syntax, i: usize) -> usize {
        use Cue::*;
        let (start, mut tail) = n.typed_call(0, "begin", 4);
        for &cue in &self.commands[i] {
            tail = match cue {
                Enable => {
                    let yes = n.push(5, 5, 9, u32::MAX, 1);
                    action(n, tail, 448, "cs_enable_pathfinding_failsafe", &[yes])
                }
                Speed(v) => {
                    let speed = n.push(6, 6, 9, u32::MAX, v.to_bits());
                    action(n, tail, 406, "cs_vehicle_speed", &[speed])
                }
                To(s, j, r) | By(s, j, r) => {
                    let (op, name) = if matches!(cue, To(..)) {
                        (378, "cs_fly_to")
                    } else {
                        (382, "cs_fly_by")
                    };
                    let pt = point(n, s, j);
                    if let Some(r) = r {
                        let radius = n.push(6, 6, 9, u32::MAX, r.to_bits());
                        action(n, tail, op + 1, name, &[pt, radius])
                    } else {
                        action(n, tail, op, name, &[pt])
                    }
                }
                Face(s, j, k) => {
                    let pt = point(n, s, j);
                    let facing = point(n, s, k);
                    action(n, tail, 380, "cs_fly_to_and_face", &[pt, facing])
                }
                Power(b) => self.power(n, tail, i, b),
                Delay(t) => delay(n, tail, t),
                Dump(j) => self.deliver(n, tail, i, j),
                Trickle => self.deliver(n, tail, i, 2),
                Hold => wait(n, tail, 1),
                Ready => assign(n, tail, 0, true),
                Release => assign(n, tail, 1, true),
                Erase => {
                    let ai = atom(n, 19, PILOTS[i].1, self.ships[i] as u32);
                    action(n, tail, 297, "ai_erase", &[ai])
                }
            };
        }
        start
    }
    pub(super) fn append(
        &self,
        n: &mut Syntax,
        globals: &mut Block,
        names: &[&str],
        h: &Hangar,
        defs: &mut Vec<(&'static str, u16, usize)>,
    ) -> Result<()> {
        if globals.bytes.len() != 4 * 0x28 || defs.len() + 1 != THREAD as usize {
            return Err(bad());
        }
        for name in SIGNALS {
            let at = globals.bytes.len();
            globals.bytes.resize(at + 0x28, 0);
            name32(globals, at, name)?;
            let no = n.push(5, 5, 9, u32::MAX, 0);
            globals
                .put_u16(at + 0x20, 5)
                .put_u32(at + 0x24, fade::datum(no));
        }
        let (start, head) = n.typed_call(0, "begin", 4);
        let init = place(n, head, self.ships[0], PILOTS[0].1);
        let inner = place(n, init, self.ships[1], PILOTS[1].1);
        let pause = delay(n, inner, 1);
        let idle = self.run(n, pause, 0, true);
        let idle = self.run(n, idle, 1, true);
        let door = checkpoint::volume_wait(n, idle, names, POSITION_VOLUMES[0], &h.positions[0])?;
        let on = self.power(n, door, 0, true);
        let depart = self.run(n, on, 0, false);
        let grace = delay(n, depart, 15);
        let ready = wait(n, grace, 0);
        let reset = assign(n, ready, 0, false);
        let saved = save(n, reset);
        let group = atom(n, 19, ASSAULT, self.assault);
        let count = call(n, 326, "ai_living_count", 7, &[group]);
        let one = n.push(7, 7, 9, u32::MAX, 1);
        let empty = call(n, 16, "<", 5, &[count, one]);
        let name = n.token(POSITION);
        let pos = n.push(7, 7, 13, name, super::hangar::POS);
        let one = n.push(7, 7, 9, u32::MAX, 1);
        let advanced = call(n, 15, ">", 5, &[pos, one]);
        let either = call(n, 6, "or", 5, &[empty, advanced]);
        let ticks = n.push(7, 7, 9, u32::MAX, 5);
        let gate = action(n, saved, 21, "sleep_until", &[either, ticks]);
        let fly = self.run(n, gate, 1, false);
        let outer = place(n, fly, self.ships[2], PILOTS[2].1);
        let fly = self.run(n, outer, 2, false);
        wait(n, fly, 0);
        defs.push((ATTACK, 1, start));
        let (idle, head) = n.typed_call(0, "begin", 4);
        action(n, head, 20, "sleep_forever", &[]);
        defs.push((WAIT, 5, idle));
        for (i, name) in PATH.into_iter().enumerate() {
            defs.push((name, 5, self.command(n, i)));
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn check<R: Read + Seek>(
    converted: &Converted,
    map: &H3Map<R>,
    mission: &Mission,
    pitch: i16,
    plan: &CommandCenter,
) {
    use crate::scenario::campaign::opening_threads::word;
    use hs::vm::{
        Cell, Pass, Vm, VmImage,
        mock::{Policy, RecordingEngine},
    };
    let mut program = Program::read(&mission.scenario.root).unwrap();
    for (name, a, b) in [
        (ATTACK, 22, 23),
        (PATH[0], 4, 5),
        (PATH[1], 9, 10),
        (PATH[2], 8, 10),
        (PATH[2], 15, 17),
        ("ai_dump_via_phantom", 2, 3),
    ] {
        let i = program.scripts.iter().position(|s| s.name == name).unwrap();
        program.scripts[i].root.args.swap(a, b);
        assert!(
            source::read(map, mission, &program, &plan.hangar).is_err(),
            "{name} accepted {a} and {b} out of order"
        );
        program.scripts[i].root.args.swap(a, b);
    }
    let read = || source::read(map, mission, &program, &plan.hangar).unwrap();
    let src = read();
    assert_eq!(src.actors.squads.len(), 11);
    assert_eq!(src.points.each_ref().map(|v| v.len()), [5, 5]);
    let mut keys = squads::required(&src.actors).unwrap();
    let key = crate::structure::key(Game::Halo3.prefix(), FourCC(*b"vehi"), UNIT);
    assert!(keys.remove(&key));
    let mut dst = converted.clone();
    assert!(bind(&mut dst, src, &keys).is_err());
    assert!(
        !dst.root
            .fixups
            .iter()
            .any(|f| matches!(f.offset, 0x160 | 0x228))
    );
    keys.insert(key);
    let bound = bind(&mut dst, read(), &keys).unwrap();
    assert_eq!(bound.ships, [5, 6, 7]);
    let rows = table(&dst.root, 0x160, 0x74).unwrap();
    assert_eq!(rows.len(), 13 * 0x74);
    let at = |i: usize, off| word(rows, i * 0x74 + off);
    for i in [8, 11] {
        assert_eq!((at(i, 0x2c), at(i + 1, 0x2c)), (1, 3));
        assert_ne!(at(i, 0x36), at(i + 1, 0x36));
        assert_eq!(at(i, 0x26), at(i + 1, 0x26));
    }
    assert_ne!(at(8, 0x26), at(11, 0x26));
    let masks = table(&dst.root, 0x228, 8).unwrap();
    assert!(
        masks
            .chunks_exact(8)
            .map(|m| word(m, 4))
            .eq([240, 16, 32, 64, 128])
    );
    link(
        &mut dst.root,
        &program,
        pitch,
        plan,
        Reach::Hangar,
        Some(&bound),
    )
    .unwrap();
    let s = fade::tests::decode(&dst.root);
    let bytes = crate::tests::disc_halo2_executable();
    let exe = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&s).unwrap();
    assert_eq!(s.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(s.unrunnable(&catalog).unwrap().is_empty());
    assert_eq!(s.scripts().len(), 13);
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    // The mock owns only the environment. It services commands actually
    // dispatched by 371 and never writes either readiness flag.
    for (casualties, advance) in [(false, false), (true, false), (false, true)] {
        let mut host = RecordingEngine::new(Policy::Truthy);
        host.keep = 16000;
        let mut vm = Vm::new(&s, &catalog, &image);
        vm.bindings.bind(
            510,
            Box::new(|e, _| Ok(Cell::from_short(if e.game_time() < 350 { 1 } else { 2 }))),
        );
        vm.bindings.bind(
            33,
            Box::new(move |e, c| {
                Ok(Cell::from_bool(match c.arguments[0].short() {
                    3 => e.game_time() >= 400,
                    95 | 142 => advance && e.game_time() >= 600,
                    _ => true,
                }))
            }),
        );
        vm.bindings.bind(
            326,
            Box::new(move |e, _| {
                Ok(Cell::from_short(if casualties && e.game_time() >= 600 {
                    0
                } else {
                    6
                }))
            }),
        );
        assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
        let mut active = [None; 3];
        let mut sent = 0;
        for tick in 0..=1350 {
            host.time = tick;
            assert_eq!(vm.update(&mut host), Pass::Done);
            while sent < host.counts.get(&365).copied().unwrap_or(0) as usize {
                let c = host
                    .log
                    .iter()
                    .filter(|c| c.index == 365)
                    .nth(sent)
                    .unwrap();
                let (ship, who, cmd) = [
                    (0, 0xc0050000u32, 9u32),
                    (1, 0xc0060000, 9),
                    (0, 5, 10),
                    (1, 0xc0060000, 11),
                    (2, 0xc0070000, 12),
                ][sent];
                assert_eq!(c.arguments, [who, cmd]);
                if let Some(slot) = active[ship].take() {
                    vm.stop_thread(slot);
                }
                active[ship] = vm.create_command_thread(&mut host, cmd as u16).unwrap();
                assert!(active[ship].is_some());
                sent += 1;
            }
            for entry in &mut active {
                if let Some(slot) = *entry {
                    let _ = vm.run_command_thread(&mut host, slot);
                    if vm.command_status(slot) == 0 {
                        *entry = None;
                    }
                }
            }
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
            if tick == 550 {
                assert_eq!(sent, 3);
                assert!(!vm.global(4).unwrap().boolean());
            }
            if tick < 600 {
                assert!(!host.counts.contains_key(&232));
            }
        }
        if !casualties && !advance {
            assert_eq!(sent, 3);
            assert!(!host.counts.contains_key(&232));
            continue;
        }
        assert_eq!(sent, 5);
        let calls = |op| {
            host.log
                .iter()
                .filter(|x| x.index == op)
                .collect::<Vec<_>>()
        };
        let loads = calls(232);
        let unloads = calls(233);
        assert_eq!((loads.len(), unloads.len()), (3, 6));
        assert_eq!(
            calls(290)
                .iter()
                .map(|x| x.arguments[0])
                .collect::<Vec<_>>(),
            (0..13u32).collect::<Vec<_>>()
        );
        assert!(
            calls(331)
                .iter()
                .map(|x| x.arguments[0])
                .eq(bound.cargo.map(|x| x.1))
        );
        assert!(
            unloads
                .iter()
                .map(|x| x.arguments[1])
                .eq([0x10000, 0x10000, 0x10001, 0x10002, 0x10003, 0x10004])
        );
        assert_eq!(unloads[0].tick - loads[0].tick, 1);
        assert_eq!(loads[1].tick - unloads[0].tick, 90);
        assert_eq!(unloads[1].tick - loads[1].tick, 1);
        assert!(loads[2].tick >= unloads[1].tick + 90);
        assert_eq!(unloads[2].tick - loads[2].tick, 1);
        assert!(vm.global(4).unwrap().boolean() && vm.global(5).unwrap().boolean());
        assert_eq!(calls(297).len(), 3);
        assert!(vm.global(3).unwrap().short() <= 3);
    }
}
