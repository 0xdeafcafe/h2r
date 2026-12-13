//! Link the Ark's pilot vehicles and authored relative animations as a unit.
//! The on-foot opening remains usable if a source graph or vehicle is absent.
use super::opening_threads::{append_scripts, delay, require_object};
use super::*;
use crate::{
    animation,
    objects::{Out, h3_key},
};
use fade::Syntax;
use h3_map::campaign::scripts::{
    Program,
    ark::{
        GLOBALS, THREADS,
        flights::{self, Flight},
    },
};
use h3_map::resource::MapSet;
use h3_map::campaign::squads::ark_transport;
use map::{
    TagId,
    scenario_layout::{OBJECT_NAME_STRIDE, OBJECT_NAMES},
};
use tags::anim_keys::Kind;

pub(super) struct Bindings<'a> {
    flights: &'a [Flight; 2],
    pub(super) bowl: Option<squads::Bindings<'a>>,
    graph: TagId,
    graph_path: &'a str,
    first: u32,
    frames: [u32; 2],
}

fn graph_out<R: Read + Seek>(set: &mut MapSet<R>, flights: &[Flight; 2]) -> Result<(Out, [u32; 2])> {
    let id = flights[0].graph;
    let key = h3_key(&set.main, id, Game::Halo3.prefix())?;
    let g = animation::read(set, id)?;
    let mut frames = [0; 2];
    if !g.nodes.first().is_some_and(|n| n.name == "hull") {
        return Err(invalid(format!("{key}: missing Pelican hull")));
    }
    for (i, f) in flights.iter().enumerate() {
        for (j, clip) in f.clips.iter().enumerate() {
            let mut matches = g.animations.iter().filter(|a| a.name == *clip);
            let Some(a) = matches.next() else {
                return Err(invalid(format!("{key}: missing clip {clip}")));
            };
            if matches.next().is_some()
                || a.kind != 0
                || a.clip.nodes != g.nodes.len()
                || a.clip.frames == 0
                || a.clip.animated_stream.is_none()
            {
                return Err(invalid(format!("{key}: invalid or unsupported clip {clip}")));
            }
            if j == 1 {
                continue;
            }
            // Frame info is zero. The actual path is keyed on the root node.
            let root = |frame| a.clip.value(0, Kind::Translation, frame);
            let first = root(0).ok_or_else(|| invalid(format!("{key}: missing root translation on {clip}")))?;
            if !(1..a.clip.frames).any(|k| root(k).is_some_and(|p| p != first)) {
                return Err(invalid(format!("{key}: no hull movement in {clip}")));
            }
            if j == 0 {
                frames[i] = a.clip.frames as u32;
                if frames[i] <= f.landing.timeout || frames[i] > i16::MAX as u32 {
                    return Err(invalid("arrival marker outside Pelican intro"));
                }
            }
        }
    }
    let (root, raw) = animation::convert(&g)?;
    Ok((
        Out {
            key,
            root,
            raw,
            refs: Refs::new(),
        },
        frames,
    ))
}

fn take(root: &mut Block, at: u32, stride: usize) -> Result<Block> {
    let Some(i) = root.fixups.iter().position(|f| f.offset == at) else {
        return Ok(Block::zeroed(0));
    };
    let FixupKind::Block { count, child } = root.fixups.remove(i).kind else {
        return Err(invalid("expected scenario block"));
    };
    if child.bytes.len() != count as usize * stride {
        return Err(invalid("bad scenario block length"));
    }
    Ok(child)
}

fn place<R: Read + Seek>(
    c: &mut Converted,
    map: &H3Map<R>,
    flights: &[Flight; 2],
    written: &BTreeSet<TagKey>,
) -> Result<u32> {
    let prefix = Game::Halo3.prefix();
    for f in flights {
        let (name, index, id) = &f.anchor;
        require_object(&c.root, *index, name, object_type::SCENERY)?;
        let anchor = h3_key(map, *id, prefix)?;
        if !written.contains(&anchor) {
            return Err(invalid(format!("missing {anchor}")));
        }
    }
    let vehicle = &flights[0].vehicle;
    let key = h3_key(map, vehicle.id, prefix)?;
    if !written.contains(&key) {
        return Err(invalid(format!("missing {key}")));
    }
    let source = (key.group, vehicle.index);
    let layout = layout_of(BlockKind::Vehicles);
    let palette = layout
        .palette
        .as_ref()
        .ok_or_else(|| invalid("no vehicle palette"))?;
    let ty = layout.object_type.ok_or_else(|| invalid("no vehicle type"))? as u8;
    let mut slots = BTreeMap::new();
    squads::extend(
        &mut c.root,
        &mut c.refs,
        palette.offset,
        0x28,
        source.0,
        &BTreeMap::from([(source, key)]),
        &mut slots,
    )?;
    let stride = layout.stride as usize;
    let mut vehicles = take(&mut c.root, layout.offset, stride)?;
    let mut names = take(&mut c.root, OBJECT_NAMES, OBJECT_NAME_STRIDE as usize)?;
    let first = names.bytes.len() / OBJECT_NAME_STRIDE as usize;
    let count = vehicles.bytes.len() / stride;
    if first + 2 > 0x280 || layout.max_count.is_some_and(|max| count + 2 > max) {
        return Err(invalid("no room for Pelican vehicles"));
    }
    for (i, f) in flights.iter().enumerate() {
        let at = names.bytes.len();
        names.bytes.resize(at + OBJECT_NAME_STRIDE as usize, 0);
        name32(&mut names, at, &f.name)?;
        names
            .put_u16(at + 0x20, ty.into())
            .put_u16(at + 0x22, (count + i) as u16);
        let start = &f.pilot;
        let p = Placement {
            block: "vehicles",
            index: count + i,
            object: None,
            position: start.position,
            rotation: [start.facing[0], start.facing[1], start.roll],
            bsp: start.bsp,
            mp: None,
            scale: 1.0,
            flags: 1,
            groups: [-1; 2],
            device_flags: 0,
            own_flags: 0,
            sound: None,
        };
        let mut row = object_placement(
            &p,
            slots[&source] as u16,
            (u16::MAX as usize - i) as u32,
            ty,
            stride,
        );
        // Insertion zero's two source starts are in BSP zero.
        if start.bsp != 0 {
            return Err(invalid("unexpected Pelican pilot BSP"));
        }
        row.put_u16(placement::NAME, (first + i) as u16)
            .put_u16(placement::ORIGIN_BSP, 0);
        vehicles.bytes.extend(row.bytes);
    }
    c.root
        .block(OBJECT_NAMES, (first + 2) as u32, names)
        .block(layout.offset, (count + 2) as u32, vehicles);
    Ok(first as u32)
}

/// Prepare a linked scenario and its additional cinematic graph together.
/// Only publish this candidate after the caller has stored the graph.
/// The third return value reports the first encounter that could not be linked.
/// The two flights still provide real arrival flags in that case.
pub fn schedule_ark_flights<R: Read + Seek>(
    c: &Converted,
    set: &mut MapSet<R>,
    mission: &Mission,
    opening: &Opening,
    written: &BTreeSet<TagKey>,
) -> Result<(Converted, Out, Option<String>)> {
    let p = Program::read(&mission.scenario.root)?;
    let flights = flights::read(&set.main, mission, opening, &p)?;
    let mut candidate = c.clone();
    let first = place(&mut candidate, &set.main, &flights, written)?;
    let (out, frames) = graph_out(set, &flights)?;
    // The common writer stages rows and dependencies before committing
    // either. A missing character must leave the flight scripts intact.
    let actors = h3_map::campaign::squads::read_ark_bowl(&set.main, mission, opening, &p);
    let combined = actors.as_ref().map_err(|why| invalid(why.to_string())).and_then(|initial| {
        // The three world-space snipers stand above the bare BSP. Bind
        // the named structure before accepting any of the ground orders.
        let (name, index) = h3_map::campaign::squads::BOWL_STAND;
        require_object(&candidate.root, index, name, object_type::CRATE)
            .or_else(|_| require_object(&candidate.root, index, name, object_type::SCENERY))?;
        let ground = h3_map::campaign::squads::read_ark_second(&set.main, mission, opening, &p)?;
        squads::merge(initial, &ground)
    });
    let with_ship = combined.as_ref().map_err(|why| invalid(why.to_string())).and_then(|both| {
        if candidate.root.fixups.iter().any(|f| f.offset == 0x228) {
            return Err(invalid("occupied Ark seat mappings"));
        }
        let riders = ark_transport::read(&set.main, mission, opening, &p)?;
        squads::merge(both, &riders)
    });
    // The writer commits the staged tag tree only on success. A rejected
    // second encounter must leave the first encounter installable.
    let (bowl, loss) = match with_ship.as_ref().map_err(|why| invalid(why.to_string()))
        .and_then(|full| squads::write_bowl(&mut candidate, full, written))
    {
        Ok(rows) => {
            let vehicle = crate::structure::key(Game::Halo3.prefix(), FourCC(*b"vehi"), ark_transport::UNIT);
            let id = candidate.refs.id(&vehicle);
            let masks = ark_transport::SEATS.into_iter().map(|(_, mask)| {
                let mut row = Block::zeroed(8);
                row.tag_id(0, id).put_u32(4, mask);
                row
            }).collect();
            crate::scenario::put_block(&mut candidate.root, 0x228, 8, masks);
            (Some(rows), None)
        }
        Err(ship) => match combined.as_ref().map_err(|why| invalid(why.to_string()))
            .and_then(|both| squads::write_bowl(&mut candidate, both, written))
        {
            Ok(rows) => (Some(rows), Some(format!("Bowl 2 passenger Phantom: {ship}"))),
            Err(second) => match actors.as_ref().map_err(|why| invalid(why.to_string()))
                .and_then(|initial| squads::write_bowl(&mut candidate, initial, written))
            {
                Ok(rows) => (Some(rows), Some(format!("Bowl 2 infantry: {second}"))),
                Err(first) => (None, Some(format!("Bowl 1: {first}"))),
            },
        },
    };
    let bindings = Bindings {
        bowl,
        flights: &flights,
        graph: candidate.refs.id(&out.key),
        graph_path: &out.key.path,
        first,
        frames,
    };
    ark::link(
        &mut candidate.root,
        &set.main,
        mission,
        opening.script_pitch,
        &p,
        Some(&bindings),
    )?;
    Ok((candidate, out, loss))
}

fn branch(n: &mut Syntax, previous: usize, test: usize) -> usize {
    let (call, head) = n.typed_call(2, "if", 4);
    let (body, tail) = n.typed_call(0, "begin", 4);
    n.link(previous, call);
    n.link(head, test);
    n.link(test, body);
    tail
}

fn unit_call(n: &mut Syntax, f: &Flight, slot: u32, op: u16, token: &str, ty: u16) -> (usize, usize) {
    let (call, head) = n.typed_call(op, token, ty);
    let name = n.token(&f.name);
    let arg = n.push(58, 51, 9, name, slot);
    n.link(head, arg);
    (call, arg)
}

fn playing(n: &mut Syntax, f: &Flight, slot: u32) -> usize {
    unit_call(n, f, slot, 207, "unit_is_playing_custom_animation", 5).0
}
fn remaining(n: &mut Syntax, f: &Flight, slot: u32) -> usize {
    unit_call(n, f, slot, 199, "unit_get_custom_animation_time", 7).0
}

fn wait(
    n: &mut Syntax,
    tail: usize,
    f: &Flight,
    slot: u32,
    period: Option<i16>,
    timeout: Option<u32>,
) -> usize {
    let (call, head) = n.typed_call(21, "sleep_until", 4);
    let (not, arg) = n.typed_call(25, "not", 5);
    let active = playing(n, f, slot);
    n.link(tail, call);
    n.link(head, not);
    n.link(arg, active);
    if let Some(ticks) = period {
        let poll = n.push(7, 7, 9, u32::MAX, ticks as u32);
        n.link(not, poll);
        if let Some(limit) = timeout {
            let max = n.push(8, 8, 9, u32::MAX, limit);
            n.link(poll, max);
        }
    }
    call
}

impl Bindings<'_> {
    pub(super) fn launch(&self, n: &mut Syntax, mut tail: usize) -> usize {
        for (i, f) in self.flights.iter().enumerate() {
            let (create, head) = n.typed_call(46, "object_create", 4);
            let name = n.token(&f.name);
            let vehicle = n.push(56, 56, 9, name, self.first + i as u32);
            n.link(tail, create);
            n.link(head, vehicle);
            tail = fade::wake(n, create, &f.command, (THREADS.len() + i) as u32);
        }
        tail
    }

    fn animation(&self, n: &mut Syntax, f: &Flight, slot: u32, clip: usize) -> usize {
        let (op, token) = if clip == 1 {
            (204, "custom_animation_relative_loop")
        } else {
            (203, "custom_animation_relative")
        };
        let (call, unit) = unit_call(n, f, slot, op, token, 5);
        let path = n.token(self.graph_path);
        let graph = n.push(36, 36, 9, path, u32::MAX);
        let sid = n.token(&f.clips[clip]);
        let name = n.push(11, 11, 9, sid, 0);
        n.0.tag_id((graph * 20 + 16) as u32, self.graph)
            .string_id((name * 20 + 16) as u32, &f.clips[clip]);
        let flag = n.push(5, 5, 9, u32::MAX, 0);
        let label = n.token(&f.anchor.0);
        let anchor = n.push(56, 50, 9, label, f.anchor.1 as u32);
        n.link(unit, graph);
        n.link(graph, name);
        n.link(name, flag);
        n.link(flag, anchor);
        call
    }

    pub(super) fn append(&self, n: &mut Syntax, scripts: &mut Block) -> Result<()> {
        let mut commands = Vec::new();
        let mut departures = Vec::new();
        for (i, f) in self.flights.iter().enumerate() {
            let slot = self.first + i as u32;
            let (entry, head) = n.typed_call(0, "begin", 4);
            let intro = self.animation(n, f, slot, 0);
            let started = branch(n, head, intro);
            let active = playing(n, f, slot);
            let started = branch(n, started, active);
            let gate = wait(
                n,
                started,
                f,
                slot,
                Some(f.landing.period),
                Some(f.landing.timeout),
            );
            // Retail announces touchdown before the end of the intro. A
            // timeout alone cannot distinguish progress from a stalled clip.
            let (ready, args) = n.typed_call(5, "and", 5);
            let live = playing(n, f, slot);
            let (advanced, compare) = n.typed_call(18, "<=", 5);
            let left = remaining(n, f, slot);
            let bound = n.push(7, 7, 9, u32::MAX, self.frames[i] - f.landing.timeout);
            n.link(args, live);
            n.link(live, advanced);
            n.link(compare, left);
            n.link(left, bound);
            let (check, test) = n.typed_call(21, "sleep_until", 4);
            let tick = n.push(7, 7, 9, u32::MAX, f.idle_period as u32);
            n.link(gate, check);
            n.link(test, ready);
            n.link(ready, tick);
            let (set, args) = n.typed_call(4, "set", 4);
            let name = n.token(GLOBALS[2 + i]);
            let flag = n.push(u16::MAX, 5, 13, name, (3 + i) as u32);
            let yes = n.push(5, 5, 9, u32::MAX, 1);
            n.link(check, set);
            n.link(args, flag);
            n.link(flag, yes);
            let exit = if i == 0 {
                "cs_lz_pelican_0_exits"
            } else {
                "cs_lz_pelican_1_exits"
            };
            let wake = fade::wake(n, set, exit, (THREADS.len() + 2 + i) as u32);
            let landed = wait(n, wake, f, slot, Some(f.idle_period), None);
            let idle = self.animation(n, f, slot, 1);
            n.link(landed, idle);
            commands.push((f.command.as_str(), 1, entry));

            let (departure, mut tail) = n.typed_call(0, "begin", 4);
            for &ticks in &f.delays {
                tail = delay(n, tail, ticks);
            }
            let (sleep, head) = n.typed_call(19, "sleep", 4);
            let left = remaining(n, f, slot);
            n.link(tail, sleep);
            n.link(head, left);
            let launch = self.animation(n, f, slot, 2);
            let started = branch(n, sleep, launch);
            let leaving = wait(n, started, f, slot, Some(f.exit.period), Some(f.exit.timeout));
            let done = wait(n, leaving, f, slot, None, None);
            let (erase, arg) = n.typed_call(52, "object_destroy", 4);
            let token = n.token(&f.name);
            let vehicle = n.push(56, 50, 9, token, slot);
            n.link(done, erase);
            n.link(arg, vehicle);
            departures.push((exit, 1, departure));
        }
        commands.extend(departures);
        append_scripts(scripts, commands)
    }
}

#[cfg(test)]
pub(super) fn check<R: Read + Seek>(c: &Converted, set: &mut MapSet<R>, mission: &Mission, opening: &Opening) {
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};

    let mut program = Program::read(&mission.scenario.root).unwrap();
    let source = flights::read(&set.main, mission, opening, &program).unwrap();
    let [a, b] = &source;
    assert_eq!((a.anchor.1, b.anchor.1), (27, 138));
    assert_eq!((a.landing.timeout, b.landing.timeout), (570, 690));
    assert_eq!((a.exit.timeout, b.exit.timeout), (150, 210));
    assert_eq!(a.delays, [90, 30, 30, 30, 90]);
    assert_eq!(b.delays, [30, 30, 30, 90]);
    assert_eq!(
        b.clips,
        [
            "070vd_pelican_intro_co_op",
            "070vd_pelican_idle_co_op",
            "070vd_pelican_exit_co_op"
        ]
    );
    let cs = program.scripts.iter_mut().find(|s| s.name == b.command).unwrap();
    cs.root
        .args
        .iter_mut()
        .find(|e| e.name.as_deref() == Some("custom_animation_relative"))
        .unwrap()
        .args[2]
        .kind = h3_map::campaign::scripts::Kind::Literal(u32::MAX);
    assert!(flights::read(&set.main, mission, opening, &program).is_err());
    let prefix = Game::Halo3.prefix();
    let anchor = crate::objects::convert_object(set, a.anchor.2, prefix, &[]).unwrap();
    assert_eq!(anchor.tags.len(), 1);
    anchor.tags[0].to_store().unwrap();
    let mut written = BTreeSet::from([anchor.key]);
    assert!(schedule_ark_flights(c, set, mission, opening, &written).is_err());
    written.insert(h3_key(&set.main, a.vehicle.id, prefix).unwrap());
    let (partial, _, loss) = schedule_ark_flights(c, set, mission, opening, &written).unwrap();
    assert!(loss.unwrap().contains("missing converted campaign squad dependencies"));
    assert!(!partial.root.fixups.iter().any(|f| matches!(f.offset, 0x158 | 0x160)));
    let mut p = Program::read(&mission.scenario.root).unwrap();
    let read = |p: &Program| h3_map::campaign::squads::read_ark_bowl(&set.main, mission, opening, p);
    let actors = read(&p).unwrap();
    assert_eq!(actors.squads.iter().map(|s| s.index).collect::<Vec<_>>(),
        [99, 261, 267, 262, 263, 266, 276]);
    assert_eq!(actors.squads[5].fireteams[1].place_on, 12);
    let keys = squads::required(&actors).unwrap();
    assert_eq!((keys.len(), keys.iter().filter(|k| k.group == FourCC(*b"char")).count()), (10, 6));
    let read_ground = |program: &Program| {
        h3_map::campaign::squads::read_ark_second(&set.main, mission, opening, program)
    };
    let ground = read_ground(&p).unwrap();
    assert_eq!(ground.squads.iter().map(|s| s.index).collect::<Vec<_>>(), [245, 104, 211]);
    assert!(squads::required(&ground).unwrap().is_subset(&keys));
    written.extend(keys);
    // A changed aircraft delay, awareness input, or pack test must not
    // silently change the timing or control flow of the ground orders.
    let mut changed = Program::read(&mission.scenario.root).unwrap();
    for (script, call, path) in [(607, 12, &[][..]), (605, 4, &[0, 3][..]), (607, 30, &[0, 1, 0][..])] {
        let mut e = &mut changed.scripts[script].root.args[call];
        for &i in path { e = &mut e.args[i]; }
        let prior = e.name.take();
        assert!(read_ground(&changed).is_err());
        let mut e = &mut changed.scripts[script].root.args[call];
        for &i in path { e = &mut e.args[i]; }
        e.name = prior;
    }
    assert!(read_ground(&changed).is_ok());
    changed.scripts[607].root.args[25].args[0].kind =
        h3_map::campaign::scripts::Kind::Literal(0x001e_ffff);
    assert!(read_ground(&changed).is_err());
    // Reject changed survivor timeouts and a misplaced live-count group,
    // even if the original operand name has been left in the string table.
    use h3_map::campaign::scripts::Kind as SourceKind;
    p.scripts[598].root.args[38].args[2].kind = SourceKind::Literal(180);
    assert!(read(&p).is_err());
    p.scripts[598].root.args[38].args[2].kind = SourceKind::Literal(1800);
    p.scripts[598].root.args[37].args[0].args[0].args[0].kind = SourceKind::Literal(0x4000_000d);
    assert!(read(&p).is_err());
    p.scripts[598].root.args[37].args[0].args[0].args[0].kind = SourceKind::Literal(0x4000_000c);
    assert!(read(&p).is_ok());
    // Reject an early third squad even when all squad names are intact.
    p.scripts[598].root.args[15].args[0].kind = h3_map::campaign::scripts::Kind::Literal(0x0000_ffff);
    assert!(read(&p).is_err());
    // Refuse the passenger gates while keeping the direct infantry intact.
    let (direct, _, loss) = schedule_ark_flights(c, set, mission, opening, &written).unwrap();
    assert!(loss.unwrap().contains("passenger Phantom"));
    assert!(!direct.root.fixups.iter().any(|f| f.offset == 0x228));
    assert!(direct.root.fixups.iter().any(|f| f.offset == 0x160
        && matches!(&f.kind, FixupKind::Block {count: 12, ..})));
    let read_ship = |p: &Program| ark_transport::read(&set.main, mission, opening, p);
    let passengers = read_ship(&p).unwrap();
    written.extend(squads::required(&passengers).unwrap());
    for (script, call, path) in [
        (600, 9, &[2][..]), // swapped rear seats
        (600, 11, &[0, 2, 1][..]), // rear strength threshold
        (600, 12, &[2][..]), // visibility timeout
        (600, 14, &[0][..]), // front unload delay
        (607, 35, &[0, 0, 0, 0][..]), // initial group
        (607, 36, &[0, 0, 1, 0, 0][..]), // transported Captain
        (607, 36, &[0, 2, 1][..]), // ramp control
    ] {
        let mut e = &mut p.scripts[script].root.args[call];
        for &i in path { e = &mut e.args[i]; }
        let old = std::mem::replace(&mut e.kind, SourceKind::Literal(0x0001_0026));
        assert!(read_ship(&p).is_err(), "{script} call {call}");
        let mut e = &mut p.scripts[script].root.args[call];
        for &i in path { e = &mut e.args[i]; }
        e.kind = old;
    }
    assert!(read_ship(&p).is_ok());
    let (mut candidate, graph, loss) = schedule_ark_flights(c, set, mission, opening, &written).unwrap();
    assert_eq!(loss, None);
    let FixupKind::Block { child: squads, count } = &candidate.root.fixups.iter()
        .find(|f| f.offset == 0x160).unwrap().kind else { panic!() };
    assert_eq!(*count, 16);
    let FixupKind::Block {child: masks, count} = &candidate.root.fixups.iter()
        .find(|f| f.offset == 0x228).unwrap().kind else {panic!()};
    assert_eq!(*count, 2);
    for (i, mask) in [0x03c0_0000u32, 0x0003_c000].into_iter().enumerate() {
        assert_eq!(&masks.bytes[8*i+4..8*i+8], &mask.to_le_bytes());
        let FixupKind::TagId(id) = &masks.fixups.iter().find(|f| f.offset as usize == i*8).unwrap().kind else {panic!()};
        assert_eq!(candidate.refs.key(*id), Some(&crate::structure::key(prefix, FourCC(*b"vehi"), ark_transport::UNIT)));
    }
    for (i, (desired, starts)) in [
        (5,5),(3,5),(2,2),(2,2),(2,2),(1,1),(1,1),(2,2),
        (3,3),(4,9),(1,1),(2,2),(1,1),(4,4),(2,2),(2,3),
    ].into_iter().enumerate() {
        let at = i * 0x74;
        let half = |n: usize| u16::from_le_bytes(squads.bytes[at + n..at + n + 2].try_into().unwrap());
        assert_eq!((half(0x2c), half(0x2e)), (desired, desired));
        let FixupKind::Block { count, child } = &squads.fixups.iter()
            .find(|f| f.offset as usize == at + 0x48).unwrap().kind else { panic!() };
        assert_eq!(*count, starts);
        if i == 12 {
            assert_eq!(child.bytes[0x1c], 32);
            assert_ne!(&child.bytes[0x28..0x2a], &[255,255]);
        }
        if i == 13 {
            assert_ne!(&child.bytes[0x20..0x22], &child.bytes[3*0x64+0x20..3*0x64+0x22]);
        }
        if i == 14 {
            assert_ne!(&child.bytes[0x22..0x24], &child.bytes[0x64+0x22..0x64+0x24]);
        }
        if (8..12).contains(&i) {
            let (source, team) = [(0, 0), (1, 0), (1, 1), (2, 0)][i - 8];
            let team = &ground.squads[source].fireteams[team];
            for (row, point) in child.bytes.chunks_exact(0x64).zip(&team.starts) {
                assert_eq!(&row[4..16], &point.position.map(f32::to_le_bytes).concat());
                assert_eq!(u16::from_le_bytes([row[0x20], row[0x21]]), half(0x36));
            }
        }
        for row in child.bytes.chunks_exact(0x64) {
            assert_ne!(&row[0x20..0x22], &[255,255]);
            assert_ne!(&row[0x22..0x24], &[255,255]);
            assert_eq!(&row[0x60..0x62], &[255,255]);
        }
    }
    candidate.to_store().unwrap();
    graph.to_store().unwrap();

    // Resolve just the script fixups to deterministic fixture values.
    let FixupKind::Block { child, .. } = &mut candidate
        .root
        .fixups
        .iter_mut()
        .find(|f| f.offset == 0x238)
        .unwrap()
        .kind
    else {
        panic!()
    };
    let mut clips = BTreeSet::new();
    let mut refs = 0;
    for f in &child.fixups {
        let value = match &f.kind {
            FixupKind::TagId(id) => {
                assert_eq!(candidate.refs.key(*id), Some(&graph.key));
                refs += 1;
                0xe555_0123u32
            }
            FixupKind::StringId(s) => {
                clips.insert(s.clone());
                map::build::string_id(clips.len(), s).unwrap()
            }
            _ => panic!("unexpected script relocation"),
        };
        let offset = f.offset as usize;
        child.bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    assert_eq!(refs, 6);
    assert_eq!(
        clips,
        source
            .iter()
            .flat_map(|f| f.clips.clone())
            .collect::<BTreeSet<_>>()
    );
    let scenario = fade::tests::decode(&candidate.root);
    assert_eq!(scenario.scripts().len(), 16);
    let bytes = crate::tests::disc_halo2_executable();
    let exe = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();

    // Rejected bind, absent playback, frozen playback, normal playback.
    for (mode, difficulty) in [(0, 1), (1, 1), (2, 1), (3, 0), (3, 1), (3, 2), (3, 3)] {
        let bind = |vm: &mut Vm<'_>| {
            vm.bindings.bind(468, Box::new(move |_, _| Ok(Cell::from_short(difficulty))));
            vm.bindings.bind(33, Box::new(move |e, c| {
                let tick = e.game_time();
                Ok(Cell::from_bool(match c.arguments[0].short() {
                    141 => tick >= 950,
                    142 => tick >= 1100,
                    204 => tick >= 1150,
                    228 => tick >= 1200,
                    267 | 238 => difficulty < 2,
                    208 => tick >= 1250,
                    209 => tick >= 1300,
                    _ => true,
                }))
            }));
            vm.bindings.bind(326, Box::new(move |e, c| {
                let tick = e.game_time();
                Ok(Cell::from_short(match c.arguments[0].0 {
                    0 => 5, // cov_b1_ini
                    // Grunts can all be dead while the Captain is still alive.
                    9 if difficulty == 2 => 0,
                    10 if difficulty == 2 && tick >= 1180 => 0,
                    9 => 4,
                    10 => 1,
                    // Initial population can unlock either through six survivors
                    // or both Captains dying with seven left. On other runs
                    // only the independent ramp condition can release it.
                    0x4000_0006 if difficulty == 0 => if tick < 1180 {7} else {6},
                    0x4000_0006 if difficulty == 2 => 7,
                    0x4000_0006 => 14,
                    0xc00a_0000 => (difficulty != 2 || tick < 1180) as i16,
                    0xc00d_0003 => (difficulty != 2 || tick < 1215) as i16,
                    0x4000_0002 if tick < 2800 => 2,
                    0x4000_0002 if tick < 3000 || difficulty == 3 => 1,
                    0x4000_0002 => 0,
                    other => panic!("unexpected Ark living-count operand {other:#x}"),
                }))
            }));
            vm.bindings.bind(328, Box::new(move |_, c| {
                assert!(matches!(c.arguments[0].0, 13 | 15) || (difficulty >= 2 && c.arguments[0].0 == 14));
                Ok(Cell::from_real(if difficulty == 1 && c.arguments[0].0 == 15 {0.5} else {1.}))
            }));
            vm.bindings.bind(340, Box::new(|_, c| {
                assert_eq!(c.arguments[0].0, 0xc00c_0000);
                Ok(Cell(0xfeed_0123))
            }));
            vm.bindings.bind(284, Box::new(|_, c| {
                assert_eq!(c.arguments[0].0, 0xc00c_0000);
                Ok(Cell(0xfeed_0124))
            }));
            vm.bindings.bind(112, Box::new(move |_, c| {
                assert_eq!(c.arguments[1].0, 0xfeed_0124);
                assert_eq!(c.arguments[2].0, 30f32.to_bits());
                Ok(Cell::from_bool(difficulty != 1))
            }));
            if difficulty == 0 {
                vm.bindings.bind(352, Box::new(move |e, c| {
                    Ok(Cell::from_short(if c.arguments[0].0 == 10 && e.game_time() >= 1140 { 3 } else { 1 }))
                }));
            }
            vm.bindings.bind(481, Box::new(move |e, _| {
                Ok(Cell::from_bool(difficulty == 1 && e.game_time() >= 1140))
            }));
            vm.bindings.bind(482, Box::new(move |e, _| {
                Ok(Cell::from_bool(difficulty == 2 && e.game_time() >= 1150))
            }));
            if mode == 0 {
                vm.bindings.bind(203, Box::new(|_, _| Ok(Cell::from_bool(false))));
            }
            vm.bindings.bind(
                207,
                Box::new(move |e, _| {
                    let t = e.game_time();
                    Ok(Cell::from_bool(
                        mode == 2 || mode == 3 && (t < 800 || (840..1200).contains(&t)),
                    ))
                }),
            );
            vm.bindings.bind(
                199,
                Box::new(move |e, _| {
                    let left = if mode == 2 {
                        800
                    } else {
                        (800 - e.game_time()).max(1)
                    };
                    Ok(Cell::from_short(left as i16))
                }),
            );
        };
        let mut host = RecordingEngine::new(Policy::Truthy);
        host.keep = 16_000;
        let mut restored_between_orders = false;
        let mut pilot = None;
        let mut dispatched = false;
        let mut vm = Vm::new(&scenario, &catalog, &image);
        bind(&mut vm);
        assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
        let end = if mode != 3 { 1300 } else if difficulty == 3 { 4700 } else { 3100 };
        for tick in 0..=end {
            host.time = tick;
            assert_eq!(vm.update(&mut host), Pass::Done);
            // The mock engine records the real dispatch but has no pilot
            // scheduler. Only service the command that the VM requested.
            if !dispatched && host.counts.contains_key(&365) {
                let call = host.log.iter().find(|c| c.index == 365).unwrap();
                assert_eq!(call.arguments, [0xc00c_0000, 15]);
                pilot = vm.create_command_thread(&mut host, 15).unwrap();
                assert!(pilot.is_some());
                dispatched = true;
            }
            if let Some(slot) = pilot {
                let _ = vm.run_command_thread(&mut host, slot);
                if vm.command_status(slot) == 0 { pilot = None; }
            }
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
            let mid = !restored_between_orders && host.counts.get(&290) == Some(&3);
            if mode == 3 {
                // The cave must dispatch independently with two live enemies.
                // The first wait outlasts 1800 ticks, and has no deadline.
                if tick == 1050 {
                    assert_eq!(vm.global(6).unwrap().short(), 0);
                }
                if tick == 1225 {
                    assert_eq!(vm.global(6).unwrap().short(), if difficulty < 2 { 27 } else { 25 });
                }
                if tick == 1400 {
                    assert_eq!(vm.global(6).unwrap().short(), 40);
                    assert!(vm.global(7).unwrap().boolean());
                }
                if tick < 3000 || difficulty == 3 && tick < 4600 {
                    assert!(!vm.global(8).unwrap().boolean(), "premature clearance at {tick}");
                }
            }
            if mode == 3 {
                if tick == 1130 {
                    assert_eq!(host.counts.get(&303), Some(&3));
                    assert!(!vm.global(9).unwrap().boolean());
                }
                if tick == 1175 {
                    assert!(!vm.global(10).unwrap().boolean());
                    assert_eq!(vm.global(9).unwrap().boolean(), difficulty == 0);
                }
                if tick == 1210 && difficulty == 2 {
                    assert!(!vm.global(10).unwrap().boolean(), "transport Captain still alive");
                }
                if tick == 1248 {
                    assert_eq!(vm.global(10).unwrap().boolean(), matches!(difficulty, 0 | 2));
                }
                if tick == 1225 {
                    assert_eq!(vm.global(9).unwrap().boolean(), matches!(difficulty, 0 | 2));
                }
            }
            if tick == 610 || mid || tick == 1130 || tick == 2900 {
                if tick == 610 {
                    assert_eq!(vm.global(3).unwrap().boolean(), mode == 3);
                    assert!(!vm.global(4).unwrap().boolean());
                }
                restored_between_orders |= mid;
                let snapshot = vm.export_state().encode();
                vm = Vm::new(&scenario, &catalog, &image);
                vm.import_state(VmState::decode(&snapshot).unwrap()).unwrap();
                bind(&mut vm);
            }
        }
        assert_eq!(host.counts.get(&46), Some(&2));
        for i in [3, 4] {
            assert_eq!(vm.global(i).unwrap().boolean(), mode == 3);
        }
        // Only advancing playback reaches the mission's cave dispatches.
        assert_eq!(vm.global(6).unwrap().short(), if mode == 3 { 40 } else { 0 });
        assert_eq!(vm.global(8).unwrap().boolean(), mode == 3);
        assert_eq!(vm.global(9).unwrap().boolean(), mode == 3);
        assert_eq!(vm.global(10).unwrap().boolean(), mode == 3);
        assert_eq!(dispatched, mode == 3);
        assert!(pilot.is_none());
        assert_eq!(vm.global(5).unwrap().short(), if mode == 3 { 40 } else { 0 });
        if mode == 3 {
            assert_eq!(host.counts.get(&588), Some(&3));
            let cave_save = host.log.iter().filter(|c| c.index == 588 && c.tick >= 1100)
                .map(|c| c.tick).collect::<Vec<_>>();
            assert_eq!(cave_save.len(), 1);
            assert!(cave_save[0] <= 1102);
            if difficulty != 0 {
                let active = host.log.iter().filter(|c| c.index == 352)
                    .take(8).map(|c| c.arguments[0]).collect::<Vec<_>>();
                assert_eq!(active, [0, 3, 4, 5, 6, 2, 1, 7]);
            }
            for who in [12, 0x4000_0007] {
                let values = host.log.iter().filter(|c| c.index == 303 && c.arguments[0] == who)
                    .map(|c| c.arguments[1]).collect::<Vec<_>>();
                assert_eq!(values, [1,0]);
            }
            let blind: Vec<_> = host.log.iter().filter(|c| c.index == 303 && c.arguments[0] == 11).collect();
            assert_eq!(blind.len(), 2);
            assert_eq!(blind[0].arguments, [11, 1]);
            assert_eq!(blind[1].arguments, [11, 0]);
            assert_eq!(host.counts.get(&479), Some(&1));
            let protect: Vec<_> = host.log.iter().filter(|c| c.index == 85).collect();
            assert_eq!(protect.len(), 1);
            assert_eq!(protect[0].tick, cave_save[0] + 5);
            assert_ne!(protect[0].arguments[0], u32::MAX);
            assert_eq!(protect[0].arguments[1], 1);
            // Active Captain, primary input, grenade input, middle via the ramp.
            let window = [(1140,1175), (1140,1141), (1150,1151), (1250,1262)][difficulty as usize];
            assert!((window.0..=window.1).contains(&blind[1].tick));
            assert!(restored_between_orders);
            let mut expected = vec![0, 1, 2, 3, 4, 5];
            if difficulty >= 2 { expected.push(6); }
            expected.push(7);
            let all: Vec<_> = host.log.iter().filter(|c| c.index == 290).collect();
            let (orders, ground) = all.split_at(expected.len());
            assert_eq!(orders.iter().map(|c| c.arguments[0]).collect::<Vec<_>>(), expected);
            let mut placed = vec![(8,0),(12,1),(13,1)];
            let mut boarded = vec![];
            if difficulty >= 2 {
                placed.push((14,1));
                boarded.push((14,0x10000));
            }
            placed.extend([(15,1),(9,3),(10,3),(11,4)]);
            boarded.extend([(15,0x10000),(13,0x10001)]);
            assert_eq!(ground.iter().map(|c| (c.arguments[0], c.tick - cave_save[0]))
                .collect::<Vec<_>>(), placed);
            let seats: Vec<_> = host.log.iter().filter(|c| c.index == 345).map(|c| {
                assert_eq!(c.tick, cave_save[0]+2);
                assert_eq!(c.arguments[1], 0xfeed_0123);
                (c.arguments[0], c.arguments[2])
            }).collect();
            assert_eq!(seats, boarded);
            let drops: Vec<_> = host.log.iter().filter(|c| c.index == 233).collect();
            assert_eq!(drops.len(),2);
            assert_eq!(drops[0].arguments, [0xfeed_0123,0x10000]);
            assert_eq!(drops[1].arguments, [0xfeed_0123,0x10001]);
            assert_eq!(drops[1].tick - drops[0].tick, 15);
            if difficulty == 1 {
                // The damaged rear squad enters the timed sight wait before cave 1.
                assert!((1400..=1435).contains(&drops[0].tick));
            } else {
                assert!((1200..=1240).contains(&drops[0].tick));
            }
            // The chapter and Bowl 1 run independently. A fast arrival
            // can reach the cave before the title thread requests its save.
            // Identify these two checkpoints by their own next commands.
            let mut saves = Vec::new();
            for op in [290, 751] {
                let at = host.log.iter().position(|c| c.index == op).unwrap();
                let prior = &host.log[at - 1];
                assert_eq!((prior.index, prior.tick), (588, host.log[at].tick), "before {op}");
                saves.push(at - 1);
            }
            assert_ne!(saves[0], saves[1]);
            for pair in orders.windows(2) {
                let ticks = if pair[1].arguments[0] == 6 { 0 } else { 1 };
                assert_eq!(pair[1].tick - pair[0].tick, ticks);
            }
            assert_eq!(host.counts.get(&203), Some(&4));
            assert_eq!(host.counts.get(&204), Some(&2));
            assert_eq!(host.counts.get(&52), Some(&2));
            for call in host.log.iter().filter(|c| matches!(c.index, 203 | 204)) {
                assert_ne!(call.arguments[0], u32::MAX);
                assert_eq!(call.arguments[1], 0xe555_0123);
                assert_ne!(call.arguments[2], 0);
                assert_eq!(call.arguments[3], 0);
                assert_ne!(call.arguments[4], u32::MAX);
            }
        } else {
            assert!(!host.counts.contains_key(&290));
            assert!(!host.counts.contains_key(&204));
            assert!(!host.counts.contains_key(&52));
        }
    }
}
