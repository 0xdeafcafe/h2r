//! Build the unit seat table and command-script points from the same map.
//! H2 keeps mounted actors on the squad list. Select each successive rider
//! from that list and dispatch commands to the actual driver, never the
//! starting location (the three placements create empty vehicles).
use super::*;
use crate::scenario::{FixupKind, FourCC, Game, put_block, put3};
use h3_map::campaign::squads::convoy::*;

const MAPPINGS: u32 = 0x228;
const SCRIPT_DATA: u32 = 0x1d8;
const FIRST: u32 = 9;
const WATCHERS: [&str; 3] = ["gauss_nav_intro", "troop_01_arrival", "troop_02_arrival"];
const FACTORY_NAV: &str = "gauss_nav_factory_a";
const FACTORY_SLOT: u32 = FIRST + COMMANDS.len() as u32 + 3;

pub(super) fn keys() -> [TagKey; 3] {
    UNITS.map(|path| crate::structure::key(Game::Halo3.prefix(), FourCC(*b"vehi"), path))
}

fn set(name: &str, slot: u16, points: Vec<Block>) -> Result<Block> {
    let mut s = Block::zeroed(0x30);
    name32(&mut s, 0, name)?;
    s.put_u16(0x28, slot).put_u16(0x2a, u16::MAX);
    put_block(&mut s, 0x20, 0x3c, points);
    Ok(s)
}

fn row(p: &Point) -> Result<Block> {
    let mut b = Block::zeroed(0x3c);
    name32(&mut b, 0, &p.name)?;
    put3(&mut b, 0x20, p.position);
    b.put_u16(0x2c, u16::MAX)
        .put_u32(0x30, u32::MAX)
        .put_f32(0x34, p.facing[0])
        .put_f32(0x38, p.facing[1]);
    Ok(b)
}

pub(super) fn install(c: &mut Converted, plan: &Plan, written: &BTreeSet<TagKey>) -> Result<()> {
    let keys = keys();
    for key in &keys {
        if !written.contains(key) {
            return Err(invalid(format!("missing convoy seat definition {key}")));
        }
    }
    if c.root.fixups.iter().any(|f| f.offset == MAPPINGS) {
        return Err(invalid("occupied Storm seat mappings"));
    }
    let rows = MASKS
        .iter()
        .map(|&(i, bits)| {
            let mut b = Block::zeroed(8);
            b.tag_id(0, c.refs.id(&keys[i])).put_u32(4, bits);
            b
        })
        .collect();
    put_block(&mut c.root, MAPPINGS, 8, rows);
    let bad = || invalid("unexpected Storm insertion point sets");
    let Some(FixupKind::Block {
        count: 1,
        child: data,
    }) = c
        .root
        .fixups
        .iter_mut()
        .find(|f| f.offset == SCRIPT_DATA)
        .map(|f| &mut f.kind)
    else {
        return Err(bad());
    };
    let Some(FixupKind::Block {
        count,
        child: starts,
    }) = data
        .fixups
        .iter_mut()
        .find(|f| f.offset == 0)
        .map(|f| &mut f.kind)
    else {
        return Err(bad());
    };
    if *count != 1 || starts.bytes.len() != 0x30 {
        return Err(bad());
    }
    // Preserve set zero (the players' insertion poses). The two route sets
    // belong to the first section in which the points are reachable.
    let mut sets = vec![starts.clone()];
    for (i, pool) in plan.points.iter().enumerate() {
        let mut points = pool.iter().map(row).collect::<Result<Vec<_>>>()?;
        if i == 0 {
            points.push(row(&plan.goal)?);
        }
        sets.push(set(SETS[i], i as u16, points)?);
    }
    *starts = crate::scenario::array(sets, 0x30);
    *count = 3;
    Ok(())
}

fn actor(n: &mut Syntax, name: &str, id: u32) -> usize {
    let t = n.token(name);
    n.push(19, 19, 9, t, id)
}
fn hog(n: &mut Syntax, slot: usize, ty: u16) -> usize {
    let (v, h) = n.typed_call(340, "ai_vehicle_get_from_starting_location", ty);
    let a = actor(n, VEHICLES[slot], 0xc0000000 | ((slot as u32) << 16));
    n.link(h, a);
    v
}
fn seat(n: &mut Syntax, i: usize) -> usize {
    let (name, value) = SEATS[i];
    let t = n.token(name);
    n.push(12, 12, 9, t, value)
}
fn rider(n: &mut Syntax, who: Rider) -> usize {
    if let Rider::Brass(i) = who {
        let (unit, h) = n.typed_call(284, "ai_get_object", 31);
        let a = actor(n, BRASS[i], 0xc0030000 | i as u32);
        n.link(h, a);
        return unit;
    }
    let (get, h) = n.typed_call(37, "list_get", 31);
    let (list, index) = match who {
        Rider::Player(i) => (n.typed_call(28, "players", 31).0, i),
        Rider::Marine(i) => {
            let (list, arg) = n.typed_call(331, "ai_actors", 31);
            let s = actor(n, "init_allies", 4);
            n.link(arg, s);
            (list, i)
        }
        Rider::Brass(_) => unreachable!(),
    };
    let index = n.push(7, 7, 9, u32::MAX, index as u32);
    n.link(h, list);
    n.link(list, index);
    get
}

pub(super) fn board(n: &mut Syntax, mut tail: usize, steps: &[Step]) {
    for &step in steps {
        match step {
            Step::Pause => tail = delay(n, tail, 1),
            Step::Load(i, s, who) => {
                let (load, h) = n.typed_call(232, "vehicle_load_magic", 4);
                let v = hog(n, i, 50);
                let mask = seat(n, s);
                let unit = rider(n, who);
                n.link(tail, load);
                n.link(h, v);
                n.link(v, mask);
                n.link(mask, unit);
                tail = load;
            }
        }
    }
}

fn driver(n: &mut Syntax, i: usize) -> usize {
    let (ai, obj) = n.typed_call(335, "object_get_ai", 19);
    let (unit, h) = n.typed_call(237, "vehicle_driver", 50);
    let v = hog(n, i, 51);
    n.link(obj, unit);
    n.link(h, v);
    ai
}

fn occupied(n: &mut Syntax, i: usize) -> usize {
    let (test, left) = n.typed_call(17, ">=", 5);
    let (living, arg) = n.typed_call(326, "ai_living_count", 7);
    let ai = driver(n, i);
    let one = n.push(7, 7, 9, u32::MAX, 1);
    n.link(left, living);
    n.link(arg, ai);
    n.link(living, one);
    test
}

// A player who takes over must never receive the AI driver's order.
fn dispatch(n: &mut Syntax, tail: usize, i: usize, command: usize) -> usize {
    let (branch, h) = n.typed_call(2, "if", 4);
    let live = occupied(n, i);
    let (run, args) = n.typed_call(365, "cs_run_command_script", 4);
    let ai = driver(n, i);
    let t = n.token(COMMANDS[command].0);
    let cmd = n.push(21, 21, 9, t, FIRST + command as u32);
    n.link(tail, branch);
    n.link(h, live);
    n.link(live, run);
    n.link(args, ai);
    n.link(ai, cmd);
    branch
}

pub(super) fn start(n: &mut Syntax, mut tail: usize) -> usize {
    // Let the final immediate seat transfer reach the actor before reading
    // driver handles. No seating failure can block the startup script.
    tail = delay(n, tail, 1);
    for (i, name) in WATCHERS.into_iter().enumerate() {
        tail = dispatch(n, tail, i, 0);
        tail = fade::wake(n, tail, name, FIRST + COMMANDS.len() as u32 + i as u32);
    }
    tail
}

fn flag(n: &mut Syntax, tail: usize, op: u16, name: &str, value: bool) -> usize {
    let (call, h) = n.typed_call(op, name, 4);
    let x = n.push(5, 5, 9, u32::MAX, value as u32);
    n.link(tail, call);
    n.link(h, x);
    call
}
fn destination(
    n: &mut Syntax,
    tail: usize,
    set: usize,
    index: usize,
    label: &str,
    radius: Option<f32>,
) -> usize {
    let (go, h) = n.typed_call(if radius.is_some() { 385 } else { 384 }, "cs_go_to", 4);
    let t = n.token(&format!("{}/{label}", SETS[set]));
    let point = n.push(28, 28, 9, t, ((set as u32 + 1) << 16) | index as u32);
    n.link(tail, go);
    n.link(h, point);
    if let Some(r) = radius {
        let x = n.push(6, 6, 9, u32::MAX, r.to_bits());
        n.link(point, x)
    }
    go
}
fn pause(n: &mut Syntax, tail: usize, lo: u32, hi: u32) -> usize {
    let (wait, h) = n.typed_call(19, "sleep", 4);
    let (rand, a) = n.typed_call(124, "random_range", 7);
    let l = n.push(7, 7, 9, u32::MAX, lo);
    let r = n.push(7, 7, 9, u32::MAX, hi);
    n.link(tail, wait);
    n.link(h, rand);
    n.link(a, l);
    n.link(l, r);
    wait
}
fn reserve(n: &mut Syntax, tail: usize, slot: usize) -> usize {
    let (reserve, h) = n.typed_call(342, "ai_vehicle_reserve", 4);
    let vehicle = hog(n, slot, 52);
    let yes = n.push(5, 5, 9, u32::MAX, 1);
    n.link(tail, reserve);
    n.link(h, vehicle);
    n.link(vehicle, yes);
    reserve
}
fn unload(n: &mut Syntax, tail: usize, slot: usize) -> usize {
    let (cmd, h) = n.typed_call(233, "vehicle_unload", 4);
    let vehicle = hog(n, slot, 50);
    let mask = if slot == 0 {
        seat(n, 0)
    } else {
        // All seats have a null mask but still carry an empty HS symbol.
        let token = n.token("");
        n.push(12, 12, 9, token, u32::MAX)
    };
    n.link(tail, cmd);
    n.link(h, vehicle);
    n.link(vehicle, mask);
    cmd
}
const UNLOAD: &str = "intro_hog_unload";

pub(super) fn cleanup(n: &mut Syntax, tail: usize) -> usize {
    fade::wake(n, tail, UNLOAD, FACTORY_SLOT + 1)
}

fn cleanup_script(n: &mut Syntax) -> usize {
    let (body, h) = n.typed_call(0, "begin", 4);
    let clear = unload(n, h, 2);
    let first = reserve(n, clear, 2);
    let wait = pause(n, first, 10, 40);
    let clear = unload(n, wait, 1);
    reserve(n, clear, 1);
    body
}

fn command(n: &mut Syntax, plan: &Plan, i: usize) -> usize {
    let (body, mut tail) = n.typed_call(0, "begin", 4);
    tail = flag(n, tail, 448, "cs_enable_pathfinding_failsafe", true);
    if matches!(i, 1..=4) {
        tail = flag(n, tail, 439, "cs_abort_on_damage", true)
    }
    if matches!(i, 2 | 3) {
        tail = flag(n, tail, 443, "cs_enable_moving", false);
        tail = flag(n, tail, 442, "cs_enable_looking", false);
    } else {
        tail = flag(n, tail, 441, "cs_enable_targeting", true);
        tail = flag(n, tail, 442, "cs_enable_looking", true);
        if i != 0 {
            tail = flag(n, tail, 434, "cs_ignore_obstacles", true)
        }
    }
    if i == 5 {
        tail = delay(n, tail, 30)
    }
    if i >= 6 {
        tail = pause(n, tail, 10, 70)
    }
    let (speed, h) = n.typed_call(406, "cs_vehicle_speed", 4);
    let value = n.push(6, 6, 9, u32::MAX, COMMANDS[i].1.to_bits());
    n.link(tail, speed);
    n.link(h, value);
    tail = speed;
    if i == 0 {
        destination(n, tail, 0, plan.points[0].len(), &plan.goal.name, None);
    }
    for &(set, label, radius) in ROUTES[i] {
        let index = plan.points[set]
            .iter()
            .position(|p| p.name == label)
            .expect("validated route point");
        tail = destination(n, tail, set, index, label, radius);
    }
    if (1..=3).contains(&i) {
        if i > 1 {
            tail = reserve(n, tail, i - 1);
        }
        unload(n, tail, i - 1);
    }
    body
}

fn arrival(n: &mut Syntax, i: usize) -> usize {
    let (body, h) = n.typed_call(0, "begin", 4);
    let (test, arg) = n.typed_call(32, "volume_test_object", 5);
    let (name, id) = if i == 0 {
        ("vol_intro_start", 0)
    } else {
        ("vol_drive_intro_end", 2)
    };
    let token = n.token(name);
    let volume = n.push(13, 13, 9, token, id);
    let v = hog(n, i, 50);
    n.link(arg, volume);
    n.link(volume, v);
    let here = factory::wait(n, h, test, None);
    let arrived = dispatch(n, here, i, i + 1);
    if i == 0 {
        let (either, left) = n.typed_call(6, "or", 5);
        let near = checkpoint::volume_test(n, ("vol_tank_room_a_start", 5));
        let (equal, arg) = n.typed_call(13, "=", 5);
        let t = n.token(WAVE);
        let wave = n.push(7, 7, 13, t, WAVE_SLOT);
        let two = n.push(7, 7, 9, u32::MAX, 2);
        n.link(left, near);
        n.link(near, equal);
        n.link(arg, wave);
        n.link(wave, two);
        let ready = factory::wait(n, arrived, either, None);
        let live = occupied(n, 0);
        let next = factory::wait(n, ready, live, None);
        let later = delay(n, next, 10);
        dispatch(n, later, 0, 4);
    }
    body
}

pub(super) fn factory_start(n: &mut Syntax, tail: usize) -> usize {
    fade::wake(n, tail, FACTORY_NAV, FACTORY_SLOT)
}

fn position(n: &mut Syntax, door: (&str, u32), op: u16, cmp: &str, value: f32) -> usize {
    let (test, h) = n.typed_call(op, cmp, 5);
    let (get, arg) = n.typed_call(257, "device_get_position", 6);
    let t = n.token(door.0);
    let d = n.push(60, 54, 9, t, door.1);
    let amount = n.push(6, 6, 9, u32::MAX, value.to_bits());
    n.link(h, get);
    n.link(arg, d);
    n.link(get, amount);
    test
}

fn navigate(n: &mut Syntax) -> usize {
    let (body, mut tail) = n.typed_call(0, "begin", 4);
    let entry = ("factory_a_entry02", 57);
    let middle = ("factory_a_middle", 54);
    for stage in 5..=8 {
        if stage == 6 {
            let closed = position(n, entry, 18, "<=", 0.);
            tail = factory::wait(n, tail, closed, None);
        }
        let (gate, mut head) = n.typed_call(5, "and", 5);
        if stage >= 6 {
            if stage != 8 {
                let test = if stage == 6 {
                    position(n, entry, 17, ">=", 0.5)
                } else {
                    position(n, entry, 15, ">", 0.)
                };
                n.link(head, test);
                head = test;
            }
            if stage >= 7 {
                let test = position(n, middle, 15, ">", if stage == 7 { 0. } else { 0.75 });
                n.link(head, test);
                head = test;
            }
        }
        let live = occupied(n, 0);
        n.link(head, live);
        tail = factory::wait(n, tail, gate, None);
        tail = delay(n, tail, 10);
        tail = dispatch(n, tail, 0, stage);
    }
    body
}

pub(super) fn scripts(n: &mut Syntax, plan: &Plan) -> Vec<(&'static str, u16, usize)> {
    let mut scripts = Vec::new();
    for (i, &(name, _)) in COMMANDS.iter().enumerate() {
        scripts.push((name, 5, command(n, plan, i)))
    }
    for (i, name) in WATCHERS.into_iter().enumerate() {
        scripts.push((name, 1, arrival(n, i)))
    }
    scripts.push((FACTORY_NAV, 1, navigate(n)));
    scripts.push((UNLOAD, 1, cleanup_script(n)));
    scripts
}
