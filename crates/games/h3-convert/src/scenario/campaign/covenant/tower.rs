//! The Covenant's first tower. Bind to the already emitted objects, AI,
//! collision homes and string fixups before replacing the outbound rows.
use super::super::{ActiveSlot, Converted, Switch, opening_threads::require_object, slots, squads};
use super::*;
use crate::scenario::{
    CONTROL_PLACEMENT, CONTROLS, DEVICE_GROUP, DEVICE_GROUPS, MACHINE_PLACEMENT, Unmapped,
    object_type,
};
use h3_map::campaign::{
    scripts::{Expr, Kind},
    squads::tower::*,
};
use map::build::FixupKind;
use std::collections::BTreeSet;
use tags::repo::TagKey;

mod cell_c;
mod hornets;

const CONTROL: &str = "lock_a_elevator_control";
const OBJECTIVE: &str = "locka02_start";
const ENTRY: &str = "locka_start";
const NEXT: &str = "objective_2_set";
const RETURN: &str = "lock_a_return";
const FLAG_SLOT: u32 = 2;

pub(super) struct Link<'a> {
    plan: Tower<'a>,
    aircraft: hornets::Link<'a>,
    shore: cell_c::Link,
    route: Route,
    enemies: [(i16, String); 2],
    group: (u32, String),
}

struct Route {
    beach: std::ops::Range<usize>,
    water: std::ops::Range<usize>,
    interior: std::ops::Range<usize>,
    lower: usize,
    upper: usize,
    back: usize,
    gates: [(usize, &'static str); 3],
}

fn invalid_route() -> crate::Error {
    invalid("missing or ambiguous first tower collision homes")
}

fn bind_devices(root: &Block, p: &Tower<'_>) -> Result<()> {
    let names = table(root, OBJECT_NAMES, OBJECT_NAME_STRIDE as usize)?;
    let group = table(root, DEVICE_GROUPS, DEVICE_GROUP)?
        .chunks_exact(DEVICE_GROUP)
        .nth(p.lift)
        .ok_or_else(|| invalid("missing tower lift group"))?;
    if !group.starts_with(b"tower1_lift\0") || group[32..36] != [0; 4] || word(group, 36) != 1 {
        return Err(invalid("unexpected tower lift initial state"));
    }
    for (i, &name) in DEVICES.iter().enumerate() {
        let (object, at, stride) = if (3..=5).contains(&i) {
            (object_type::CONTROL, CONTROLS, CONTROL_PLACEMENT)
        } else {
            (
                object_type::MACHINE,
                block(BlockKind::Machines).offset,
                MACHINE_PLACEMENT,
            )
        };
        let id = p.devices[i];
        require_object(root, id, name, object)?;
        let slot = word(names, id * OBJECT_NAME_STRIDE as usize + 0x22) as usize;
        let row = table(root, at, stride)?
            .chunks_exact(stride)
            .nth(slot)
            .ok_or_else(|| invalid(format!("missing tower placement {name}")))?;
        let position = if matches!(i, 0 | 3 | 4) {
            p.lift as u16
        } else {
            u16::MAX
        };
        if word(row, placement::NAME) as usize != id
            || word(row, placement::FLAGS) & 0x41 != 0
            || word(row, placement::POWER_GROUP) != u16::MAX
            || word(row, placement::POSITION_GROUP) != position
            || word(row, placement::DEVICE_FLAGS) != [0, 0, 2, 0, 2, 6, 0][i]
        {
            return Err(invalid(format!("unusable first tower placement {name}")));
        }
    }
    Ok(())
}

fn bind_route(
    m: &Mission,
    switches: &[Switch],
    slots: &[ActiveSlot],
    root: &mut Block,
) -> Result<Route> {
    let [beach, lower, upper, flight, cell] = switches else {
        return Err(invalid_route());
    };
    if (
        beach.from, beach.to, lower.from, lower.to, upper.from, upper.to,
    ) != (1, 2, 2, 3, 3, 4)
        || !matches!(beach.commit.as_slice(),[a,b] if a.volume==170 && b.volume==213)
        || !matches!(lower.commit.as_slice(),[a] if a.volume==1)
        || !matches!(upper.commit.as_slice(),[a] if a.volume==171)
        || (cell.from, cell.to, cell.retained()) != (5, 6, 32)
        || !matches!(cell.commit.as_slice(),[a] if a.volume==183 && !a.teleport_vehicles)
        || (flight.from, flight.to, flight.retained()) != (2, 5, 3)
        || !matches!(flight.commit.as_slice(),[a] if a.volume==172 && !a.teleport_vehicles)
    {
        return Err(invalid_route());
    }
    let mut groups = slots.chunk_by(|a, b| a.zone == b.zone);
    let (Some(start), Some(outside), Some(inside), Some(top), Some(water), Some(interior), None) = (
        groups.next(),
        groups.next(),
        groups.next(),
        groups.next(),
        groups.next(),
        groups.next(),
        groups.next(),
    ) else {
        return Err(invalid_route());
    };
    if [start[0].zone, outside[0].zone, inside[0].zone, top[0].zone] != [1, 2, 3, 4]
        || water[0].zone != flight.to
        || interior[0].zone != cell.to
        || inside.len() != 1
        || slots.len() > 16
        || table(root, super::super::BSPS, super::super::BSP)?.len()
            != slots.len() * super::super::BSP
    {
        return Err(invalid_route());
    }
    let base = start.len();
    let lower_id = base + outside.len();
    let volumes = m
        .scenario
        .root
        .block("trigger_volumes")
        .ok_or_else(invalid_route)?;
    let landing = |group: &[ActiveSlot], s: &Switch, mask: u32, v: usize| {
        if group.iter().any(|part| {
            part.full.len() != s.members.len()
                || !part
                    .geometry
                    .members
                    .iter()
                    .map(|m| &m.source)
                    .eq(&s.members)
        }) {
            return Err(invalid_route());
        }
        let shared: Vec<_> = s
            .members
            .iter()
            .map(|m| mask & (1 << m.bsp_index) != 0)
            .collect();
        slots::entry_slot(group, &shared, volumes.get(v).ok_or_else(invalid_route)?)
    };
    let back = base + landing(outside, beach, lower.retained(), 170)?;
    let upper_id = lower_id + 1 + landing(top, upper, upper.retained(), 171)?;
    // Trigger 172 is a normal commit in the retained airspace. Neither
    // preparation 69 nor the independently woken flight thread commits.
    let entry = landing(water, flight, flight.retained(), 172)?;
    let lock = slots.len() - interior.len();
    let shore = lock - water.len();
    let destination = shore + entry;
    let landing = lock + landing(interior, cell, cell.retained(), 183)?;
    if slots[landing].full.first() != Some(&true)
        || !water.iter().any(|slot| slot.full.get(2) == Some(&true))
    {
        return Err(invalid_route());
    }
    let mut onward: BTreeSet<_> = (base..lower_id).map(|i| (172, i, destination)).collect();
    onward.extend((shore..lock).map(|i| (183, i, landing)));
    let origin = outside
        .iter()
        .find(|s| s.full.get(1) == Some(&true))
        .ok_or_else(invalid_route)?;
    let resident = &water[entry];
    for i in [0, 1] {
        let a = origin.geometry.members.get(i).ok_or_else(invalid_route)?;
        let b = resident.geometry.members.get(i).ok_or_else(invalid_route)?;
        if a.source.bsp_index != i
            || b.source.bsp_index != i
            || a.checksum != b.checksum
            || a.clusters.len() != b.clusters.len()
            || resident.full.get(1) != Some(&true)
        {
            return Err(invalid_route());
        }
    }
    // Keep every within-zone partition row. Both tower boundaries become
    // one-shot HS waits so neither reopens on the descent or beach return.
    let mut expected: BTreeSet<_> = (base..lower_id).map(|i| (1, i, lower_id)).collect();
    expected.insert((171, lower_id, upper_id));
    let entries = table(root, 0x130, 14)?;
    let mut keep = Vec::new();
    for row in entries.chunks_exact(14) {
        let key = (
            word(row, 0) as usize,
            word(row, 2) as usize,
            word(row, 4) as usize,
        );
        if matches!(key.0, 172 | 183) && !onward.remove(&key) {
            return Err(invalid_route());
        }
        if matches!(key.0, 1 | 171) {
            if !expected.remove(&key) {
                return Err(invalid_route());
            }
        } else {
            keep.extend_from_slice(row)
        }
    }
    if !expected.is_empty() || !onward.is_empty() {
        return Err(invalid_route());
    }
    let Some(FixupKind::Block { count, child }) = root
        .fixups
        .iter_mut()
        .find(|f| f.offset == 0x130)
        .map(|f| &mut f.kind)
    else {
        return Err(invalid_route());
    };
    if !child.fixups.is_empty() {
        return Err(invalid_route());
    }
    *count = (keep.len() / 14) as u32;
    child.bytes = keep;
    Ok(Route {
        beach: base..lower_id,
        water: shore..lock,
        interior: lock..slots.len(),
        lower: lower_id,
        upper: upper_id,
        back,
        gates: [
            (1, "zone_set:set_cell_a_int"),
            (171, "zone_set:set_cell_a_int02"),
            (170, "zone_set:set_beach:02"),
        ],
    })
}

/// Link the first shield generator only when its authored actors, group,
/// controls, geometry and dependencies are all present.
pub fn schedule_tower<R: Read + Seek>(
    dst: &mut Converted,
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    switches: &[Switch],
    slots: &[ActiveSlot],
    written: &BTreeSet<TagKey>,
) -> Result<()> {
    let program = Program::read(&mission.scenario.root)?;
    let plan = read(map, mission, &program)?;
    let mut out = dst.clone();
    bind_devices(&out.root, &plan)?;
    let route = bind_route(mission, switches, slots, &mut out.root)?;
    let flight = h3_map::campaign::transition::read_hornets(map, mission, &program)?;
    let actors = squads::merge(&plan.actors, &flight.actors)?;
    let cell = h3_map::campaign::squads::cell_c::read(map, mission, &program)?;
    let actors = squads::merge(&actors, &cell.actors)?;
    let rows = squads::write_tower(&mut out, &actors, written)?;
    let aircraft = hornets::bind(&mut out, flight, &rows, slots, route.water.clone())?;
    let shore = cell_c::bind(cell, &rows)?;
    let enemies = rows
        .placements
        .iter()
        .take(plan.actors.squads.len())
        .map(|(i, s)| (*i, s.name.clone()))
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| invalid("missing tower defenders"))?;
    let index = *rows
        .groups
        .get(&plan.group)
        .ok_or_else(|| invalid("unbound tower defenders"))?;
    let name = plan
        .actors
        .groups
        .iter()
        .find(|g| g.index == plan.group)
        .ok_or_else(|| invalid("missing tower group"))?
        .name
        .clone();
    let link = Link {
        plan,
        aircraft,
        shore,
        route,
        enemies,
        group: (0x4000_0000 | index as u32, name),
    };
    super::link(&mut out.root, map, mission, opening, &program, Some(&link))?;
    out.report.unmapped.push(Unmapped{key:out.key.clone(),count:1,dropped:false,
        why:"first tower uses authored upper-room starts without AI orders, kneeling, dialogue or cinematics. Ground-floor and departure squads, escort Pelican, other air forces, pilot task conditions, Elite drops, task-dependent waves and third elevator remain unlinked. H2 retains aircraft yaw and pitch without roll".into()});
    *dst = out;
    Ok(())
}

fn atom(n: &mut Syntax, op: u16, ty: u16, name: &str, v: u32) -> usize {
    let token = if name.is_empty() {
        u32::MAX
    } else {
        n.token(name)
    };
    n.push(op, ty, 9, token, v)
}
fn call(n: &mut Syntax, op: u16, name: &str, ty: u16, args: &[usize]) -> usize {
    let (id, mut prev) = n.typed_call(op, name, ty);
    for &arg in args {
        n.link(prev, arg);
        prev = arg;
    }
    id
}

fn flag(n: &mut Syntax, lvalue: bool) -> usize {
    let token = n.token(FLAG);
    n.push(if lvalue { u16::MAX } else { 5 }, 5, 13, token, FLAG_SLOT)
}

// Re-emit the source lift loop as a tree. Both the empty-lift descent and
// the occupied wait on g_tower1 must survive inside the outer sleep_until.
fn control(n: &mut Syntax, p: &Tower<'_>, e: &Expr, ty: u16) -> Result<usize> {
    let bad = || {
        invalid(format!(
            "unsupported first tower lift expression {:?}",
            e.id
        ))
    };
    let name = e.name.as_deref().unwrap_or("");
    if e.kind == Kind::Global(p.flag) && name == FLAG && ty == 5 {
        return Ok(flag(n, false));
    }
    if let Kind::Literal(v) = e.kind {
        return Ok(match (e.ty, ty) {
            ("boolean", 5) if v >> 24 <= 1 => atom(n, 5, 5, "", v >> 24),
            ("real", 6) if matches!(v, 0 | 0x3f000000 | 0x3f800000) => atom(n, 6, 6, "", v),
            ("short", 7) if matches!(v >> 16, 1 | 5) => atom(n, 7, 7, "", v >> 16),
            ("device", 54)
                if DEVICES
                    .iter()
                    .zip(p.devices)
                    .any(|(&s, i)| s == name && i == (v >> 16) as usize) =>
            {
                atom(n, 60, 54, name, v >> 16)
            }
            ("device_group", 18) if name == LIFT && v as u16 as usize == p.lift => {
                let i = p.lift as u32;
                atom(n, 18, 18, name, ((0xe564 + i) << 16) | i)
            }
            _ => return Err(bad()),
        });
    }
    if e.kind != Kind::Builtin {
        return Err(bad());
    }
    let len = e.args.len();
    if name == "volume_test_players" && ty == 5 {
        let [v] = e.args.as_slice() else {
            return Err(bad());
        };
        if v.name.as_deref() != Some(TESTS[2])
            || v.kind != Kind::Literal((p.tests[2] as u32) << 16 | 0xffff)
        {
            return Err(bad());
        }
        return Ok(checkpoint::volume_test(n, (TESTS[2], p.tests[2] as u16)));
    }
    let (op, types): (u16, &[u16]) = match (name, ty, len) {
        ("begin", 4 | 5, 1..) => (0, &[]),
        ("if", 4, 2) => (2, &[5, 4]),
        ("if", 4, 3) => (2, &[5, 4, 4]),
        (">", 5, 2) => (15, &[6, 6]),
        ("<", 5, 2) => (16, &[6, 6]),
        (">=", 5, 2) => (17, &[6, 6]),
        ("<=", 5, 2) => (18, &[6, 6]),
        ("sleep", 4, 1) => (19, &[7]),
        ("sleep_until", 4, 1) => (21, &[5]),
        ("sleep_until", 4, 2) => (21, &[5, 7]),
        ("not", 5, 1) => (25, &[5]),
        ("device_set_power", 4, 2) => (254, &[54, 6]),
        ("device_set_position", 4, 2) => (256, &[54, 6]),
        ("device_get_position", 6, 1) => (257, &[54]),
        ("device_set_position_immediate", 4, 2) => (258, &[54, 6]),
        ("device_group_change_only_once_more_set", 4, 2) => (265, &[18, 5]),
        _ => return Err(bad()),
    };
    let (id, mut tail) = n.typed_call(op, name, ty);
    for (i, arg) in e.args.iter().enumerate() {
        let target = if op == 0 {
            if i + 1 == len { ty } else { 4 }
        } else {
            types[i]
        };
        let child = control(n, p, arg, target)?;
        n.link(tail, child);
        tail = child;
    }
    Ok(id)
}

struct Thread<'a> {
    n: &'a mut Syntax,
    root: usize,
    tail: usize,
}
impl<'a> Thread<'a> {
    fn new(n: &'a mut Syntax) -> Self {
        let (root, tail) = n.typed_call(0, "begin", 4);
        Self { n, root, tail }
    }
    fn add(&mut self, id: usize) {
        self.n.link(self.tail, id);
        self.tail = id;
    }
    fn action(&mut self, op: u16, name: &str, args: &[usize]) {
        let id = call(self.n, op, name, 4, args);
        self.add(id);
    }
    fn wait(&mut self, test: usize, period: u32) {
        let poll = atom(self.n, 7, 7, "", period);
        self.action(21, "sleep_until", &[test, poll]);
    }
    fn active(&mut self, range: std::ops::Range<usize>) {
        let tests: Vec<_> = range
            .map(|i| {
                let get = call(self.n, 510, "structure_bsp_index", 7, &[]);
                let v = atom(self.n, 7, 7, "", i as u32);
                call(self.n, 13, "=", 5, &[get, v])
            })
            .collect();
        let test = if tests.len() == 1 {
            tests[0]
        } else {
            call(self.n, 6, "or", 5, &tests)
        };
        self.wait(test, 1);
    }
    fn volume(&mut self, (i, name): (usize, &str), poll: u32) {
        let test = checkpoint::volume_test(self.n, (name, i as u16));
        self.wait(test, poll);
    }
    fn switch(&mut self, gate: (usize, &str), slot: usize) {
        self.volume(gate, 1);
        let id = atom(self.n, 7, 7, "", slot as u32);
        self.action(508, "switch_bsp", &[id]);
        self.active(slot..slot + 1);
    }
    fn device(&mut self, p: &Tower<'_>, i: usize, op: u16, name: &str, value: f32) {
        let d = atom(self.n, 60, 54, DEVICES[i], p.devices[i] as u32);
        let arg = if op == 263 {
            atom(self.n, 5, 5, "", value as u32)
        } else {
            atom(self.n, 6, 6, "", value.to_bits())
        };
        self.action(op, name, &[d, arg]);
    }
    fn marker(&mut self, name: &str) -> usize {
        // The panel attaches at the model origin. Its empty marker is
        // still a string_id symbol and requires a valid HS spelling.
        let token = self.n.token(name);
        let arg = self.n.push(11, 11, 9, token, 0);
        if !name.is_empty() {
            self.n.0.string_id((arg * 20 + 16) as u32, name);
        }
        arg
    }
    fn wake(&mut self, name: &str, i: u32) {
        self.tail = fade::wake(self.n, self.tail, name, i)
    }
    fn save(&mut self) {
        self.tail = save(self.n, self.tail)
    }
    fn delay(&mut self, ticks: i16) {
        self.tail = delay(self.n, self.tail, ticks)
    }
    fn count(&mut self, (id, name): &(u32, String), alive: bool) {
        let g = atom(self.n, 19, 19, name, *id);
        let count = call(self.n, 326, "ai_living_count", 7, &[g]);
        let zero = atom(self.n, 7, 7, "", 0);
        let (op, name) = if alive { (15, ">") } else { (18, "<=") };
        let test = call(self.n, op, name, 5, &[count, zero]);
        self.wait(test, if alive { 1 } else { 5 });
    }
}

impl Link<'_> {
    pub(super) fn append(
        &self,
        n: &mut Syntax,
        scripts: &mut Block,
        globals: &mut Block,
    ) -> Result<()> {
        let p = &self.plan;
        let route = &self.route;
        if scripts.bytes.len() != 4 * 0x28 || globals.bytes.len() != FLAG_SLOT as usize * 0x28 {
            return Err(invalid("unexpected Covenant thread base"));
        }
        let at = globals.bytes.len();
        globals.bytes.resize(at + 0x28, 0);
        name32(globals, at, FLAG)?;
        let off = atom(n, 5, 5, "", 0);
        globals
            .put_u16(at + 0x20, 5)
            .put_u32(at + 0x24, fade::datum(off));

        // Gate each switch once. H2's automatic rows cannot express
        // zone_set_trigger_volume_enable after entry or a return phase.
        let mut entry = Thread::new(n);
        entry.active(route.beach.clone());
        entry.switch(route.gates[0], route.lower);
        for i in 0..3 {
            let name = atom(entry.n, 56, 56, DEVICES[i], p.devices[i] as u32);
            entry.action(46, "object_create", &[name]);
        }
        entry.delay(1);
        let lift = atom(entry.n, 56, 50, DEVICES[0], p.devices[0] as u32);
        let marker = entry.marker(MARKER);
        let panel = atom(entry.n, 56, 50, DEVICES[1], p.devices[1] as u32);
        let origin = entry.marker("");
        entry.action(74, "objects_attach", &[lift, marker, panel, origin]);
        entry.volume((p.tests[0], TESTS[0]), 5);
        entry.wake(CONTROL, 5);
        entry.wake(OBJECTIVE, 6);
        entry.switch(route.gates[1], route.upper);
        let enter = entry.root;

        let cycle = control(n, p, p.control, 4)?;
        let mut objective = Thread::new(n);
        objective.volume((p.tests[1], TESTS[1]), 5);
        for (index, name) in &self.enemies {
            let place = squads::place_count(objective.n, *index, name, None);
            objective.add(place);
        }
        // A failed placement must not be mistaken for a cleared room.
        objective.count(&self.group, true);
        objective.count(&self.group, false);
        objective.save();
        for i in [5, 2] {
            objective.device(p, i, 254, "device_set_power", 1.0);
        }
        let target = atom(objective.n, 60, 54, DEVICES[5], p.devices[5] as u32);
        let value = call(objective.n, 257, "device_get_position", 6, &[target]);
        let zero = atom(objective.n, 6, 6, "", 0);
        let clicked = call(objective.n, 15, ">", 5, &[value, zero]);
        objective.wait(clicked, 1);
        objective.device(p, 2, 263, "device_operates_automatically_set", 0.);
        objective.device(p, 2, 256, "device_set_position", 0.);
        let first = atom(objective.n, 8, 8, "", 0);
        objective.action(752, "objectives_finish_up_to", &[first]);
        let global = flag(objective.n, true);
        let yes = atom(objective.n, 5, 5, "", 1);
        objective.action(4, "set", &[global, yes]);
        objective.wake(NEXT, 7);
        objective.wake(RETURN, 8);
        objective.wake(hornets::FLIGHT, 10);
        objective.wake(cell_c::DISPATCH, 16);
        objective.save();
        objective.volume((p.tests[3], TESTS[3]), 30);
        objective.volume((p.tests[4], TESTS[4]), 5);
        objective.active(route.beach.clone());
        objective.device(p, 6, 258, "device_set_position_immediate", 0.);
        objective.device(p, 6, 254, "device_set_power", 0.);
        objective.delay(1);
        objective.wake(hornets::SPAWN, 9);
        let clear = objective.root;

        let mut next = Thread::new(n);
        next.delay(30);
        let second = atom(next.n, 8, 8, "", 1);
        next.action(751, "objectives_show_up_to", &[second]);
        let show = next.root;
        let mut back = Thread::new(n);
        back.active(route.upper..route.upper + 1);
        back.switch(route.gates[0], route.lower);
        back.switch(route.gates[2], route.back);
        append_scripts(
            scripts,
            vec![
                (ENTRY, 0, enter),
                (CONTROL, 1, cycle),
                (OBJECTIVE, 1, clear),
                (NEXT, 1, show),
                (RETURN, 1, back.root),
            ],
        )?;
        self.aircraft.append(n, scripts)?;
        self.shore.append(n, scripts, route)
    }
}

#[cfg(test)]
pub(crate) fn check_tower(
    root: &Block,
    upper: usize,
    back: usize,
    arrival: usize,
    interior: usize,
) {
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};
    let switches = table(root, 0x130, 14).unwrap();
    assert!(
        switches
            .chunks_exact(14)
            .all(|r| !matches!(word(r, 0), 1 | 171))
    );
    fn child(parent: &Block, offset: u32) -> &Block {
        parent
            .fixups
            .iter()
            .find_map(|f| match &f.kind {
                FixupKind::Block { child, .. } if f.offset == offset => Some(child),
                _ => None,
            })
            .unwrap()
    }
    let rows = child(root, 0x160);
    assert_eq!(rows.bytes.len(), 22 * 0x74);
    for squad in [8, 9] {
        let starts = child(rows, squad * 0x74 + 0x48);
        assert_eq!(word(&starts.bytes, 0x2a), 3);
        assert_eq!(word(&starts.bytes, 0x64 + 0x2a), 2);
        for offset in [0x34, 0x64 + 0x34] {
            assert!(starts.fixups.iter().any(|f| f.offset==offset && f.kind==FixupKind::StringId("anti_air".into())));
        }
    }
    for (squad, count) in [(15, 4), (16, 6), (17, 8)] {
        assert_eq!(word(&rows.bytes, squad * 0x74 + 0x2c), count);
        let starts = child(rows, (squad * 0x74 + 0x48) as u32);
        assert!(starts.bytes.chunks_exact(0x64).all(|s| word(s, 0x3e) == 2));
    }
    let scenario = fade::tests::decode(root);
    let bytes = crate::tests::disc_halo2_executable();
    let exe = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    for (present, players, seated) in [
        (false, 1, false),
        (true, 1, false),
        (true, 1, true),
        (true, 2, true),
        (true, 3, true),
        (true, 4, true),
    ] {
        let mut host = RecordingEngine::new(Policy::Neutral);
        host.keep = 8192;
        let mut vm = Vm::new(&scenario, &catalog, &image);
        vm.bindings
            .bind(38, Box::new(move |_, _| Ok(Cell::from_short(players))));
        vm.bindings
            .bind(569, Box::new(move |_, _| Ok(Cell::from_bool(players > 1))));
        // Give each vehicle the identity of its starting location. Only
        // the last eligible player craft has a driver in this trace.
        vm.bindings.bind(340, Box::new(|_, c| Ok(c.arguments[0])));
        vm.bindings.bind(
            223,
            Box::new(move |e, c| {
                let driver = 0xc000_0000 | ((players as u32 + 1) << 16);
                Ok(Cell::from_bool(
                    seated && e.game_time() >= 500 && c.arguments[0].0 == driver,
                ))
            }),
        );
        vm.bindings.bind(
            34,
            Box::new(|e, c| {
                assert_eq!(c.arguments[0].short(), 75);
                Ok(Cell::from_bool(e.game_time() >= 620))
            }),
        );
        vm.bindings.bind(
            510,
            Box::new(move |e, _| {
                let slot = match e.game_time() {
                    ..=29 => 1,
                    30..=59 => 2,
                    60..=149 => 4,
                    150..=329 => upper,
                    330..=399 => 4,
                    400..=639 => back,
                    640..=839 => arrival,
                    _ => interior,
                };
                Ok(Cell::from_short(slot as i16))
            }),
        );
        vm.bindings.bind(
            33,
            Box::new(move |e, call| {
                let time = e.game_time();
                let entered = match call.arguments[0].short() {
                    1 => (40..80).contains(&time) || time >= 310,
                    4 => time >= 61,
                    15 => time >= 430,
                    39 => time >= 120,
                    75 => time >= 570,
                    115 => true,
                    171 => time >= 130,
                    96 => time >= 315,
                    98 => time >= 335,
                    170 => time >= 370,
                    70 => seated && time >= 660,
                    251 => players <= 2 && time >= 770,
                    43 => seated && time >= 860,
                    109 => time >= 900,
                    102 => time >= 910,
                    79 => time >= 930,
                    81 => players == 1 && time >= 1000,
                    101 => players == 2 && time >= 1000,
                    other => panic!("unexpected tower volume {other}"),
                };
                Ok(Cell::from_bool(entered))
            }),
        );
        vm.bindings.bind(
            326,
            Box::new(move |e, call| {
                if matches!(call.arguments[0].0, 20 | 21) {
                    let live = players >= 3
                        && e.game_time() >= 750
                        && call.arguments[0].0 == players as u32 + 17;
                    return Ok(Cell::from_short(i16::from(live)));
                }
                assert_eq!(call.arguments[0].0 >> 16, 0x4000);
                Ok(Cell::from_short(if present && e.game_time() < 200 {
                    5
                } else {
                    0
                }))
            }),
        );
        vm.bindings.bind(
            585,
            Box::new(move |e, _| Ok(Cell::from_bool(players == 1 && e.game_time() >= 970))),
        );
        // In this VM the device handles are opaque. Supply the observed
        // sequence of positions, independently of the AI and volume gates.
        vm.bindings.bind(
            257,
            Box::new(|e, _| {
                Ok(Cell::from_real(match e.game_time() {
                    100..=180 | 240..=289 | 340.. => 1.,
                    _ => 0.,
                }))
            }),
        );
        assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
        let mut pilots = Vec::new();
        let mut finished = [None; 2];
        for tick in 0..=1090 {
            host.time = tick;
            assert_eq!(vm.update(&mut host), Pass::Done);
            // The recording host has no AI scheduler. Run the two
            // dispatched commands in real VM command threads.
            if tick == 420 && present {
                assert!(
                    host.log
                        .iter()
                        .filter(|c| c.index == 365)
                        .map(|c| c.arguments[1])
                        .take(2)
                        .eq([12, 13])
                );
                for command in [12, 13] {
                    pilots.push(
                        vm.create_command_thread(&mut host, command)
                            .unwrap()
                            .unwrap(),
                    );
                }
            }
            for (i, &slot) in pilots.iter().enumerate() {
                if finished[i].is_none() {
                    let _ = vm.run_command_thread(&mut host, slot);
                    if vm.command_status(slot) == 0 {
                        finished[i] = Some(tick);
                    }
                }
            }
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
            if tick == 220 {
                assert!(!vm.global(FLAG_SLOT as usize).unwrap().boolean());
                assert_eq!(host.counts.get(&508), Some(&2));
                let state = vm.export_state().encode();
                vm.import_state(VmState::decode(&state).unwrap()).unwrap();
            }
        }
        let changes: Vec<_> = host
            .log
            .iter()
            .filter(|e| e.index == 508)
            .map(|e| e.arguments[0] as usize)
            .collect();
        assert_eq!(host.counts.get(&74), Some(&1));
        let operands = |op: u16, i: usize| {
            host.log
                .iter()
                .filter(|c| c.index == op)
                .map(|c| c.arguments[i])
                .collect::<Vec<_>>()
        };
        let mut placements = vec![0, 1];
        let mut commands = Vec::new();
        if present {
            placements.extend([2, 3]);
            commands.extend([12, 13]);
            if players == 1 {
                placements.push(6);
                commands.push(14);
            } else {
                placements.extend(4..(2 + players as u32));
            }
            if seated {
                commands.push(15);
            }
            // Zone 5 dispatches the batteries even when the independent
            // seat wait has not passed. A mere zone hop never clears AI.
            placements.extend(7..11);
            if seated {
                placements.extend(11..18);
                if players <= 2 {
                    placements.extend([18, 19]);
                }
                let at = |i| {
                    host.log
                        .iter()
                        .find(|c| c.index == 290 && c.arguments[0] == i)
                        .unwrap()
                        .tick
                };
                assert!(at(11) >= 660);
                assert!(at(12) >= at(11) + 60 && at(12) >= if players <= 2 { 770 } else { 750 });
                assert!(at(14) >= 931);
                assert!(at(15) > at(14) && at(16) > at(15) && at(17) > at(16));
                if players <= 2 {
                    assert!(at(18) >= 1000);
                }
            }
            assert_eq!(operands(383, 0), [0x10000, 0x10002]);
            assert_eq!(operands(379, 0), [0x10001, 0x10003]);
            assert_eq!(operands(398, 1), [0x20000, 0x20000]);
            assert_eq!(host.counts.get(&233), Some(&2));
            assert!(
                host.log
                    .iter()
                    .filter(|c| c.index == 233)
                    .all(|c| c.tick >= 460)
            );
            if seated && players <= 2 {
                assert_eq!(finished[1].unwrap() - finished[0].unwrap(), 30);
            } else {
                // The pilots wait on the first pair only, even though
                // the main thread accepts co-op craft three and four.
                assert_eq!(finished, [None; 2]);
            }
        }
        assert_eq!(operands(290, 0), placements);
        assert_eq!(operands(365, 1), commands);
        let board = host
            .log
            .iter()
            .filter(|c| c.index == 343)
            .collect::<Vec<_>>();
        assert_eq!(
            board.len(),
            if !seated {
                0
            } else if players == 1 {
                4
            } else {
                2
            }
        );
        assert!(
            board
                .iter()
                .all(|c| c.tick >= if players == 1 { 590 } else { 620 }
                    && c.arguments[0] == c.arguments[1]
                    && c.arguments[2] == 0x10000)
        );
        assert_eq!(
            host.log
                .iter()
                .filter(|c| c.index == 588 && (640..660).contains(&c.tick))
                .count(),
            if present && players == 1 {
                1 + usize::from(seated)
            } else {
                0
            }
        );
        assert_eq!(
            host.log
                .iter()
                .filter(|c| c.index == 588 && (660..840).contains(&c.tick))
                .count(),
            usize::from(seated)
        );
        let safe = host
            .log
            .iter()
            .filter(|c| c.index == 588 && c.tick >= 840)
            .collect::<Vec<_>>();
        assert_eq!(safe.len(), usize::from(seated && players == 1));
        assert!(safe.iter().all(|c| c.tick >= 970));
        assert_eq!(vm.global(FLAG_SLOT as usize).unwrap().boolean(), present);
        if present {
            assert_eq!(changes, [4, upper, 4, back]);
            assert_eq!(host.counts.get(&752), Some(&1));
            assert_eq!(host.counts.get(&265), Some(&4));
            assert_eq!(host.counts.get(&258), Some(&2));
            assert!(host.log.iter().find(|e| e.index == 752).unwrap().tick >= 240);
        } else {
            assert_eq!(changes, [4, upper]);
            assert!(!host.counts.contains_key(&752));
            assert!(!host.counts.contains_key(&265));
        }
    }
}

#[test]
fn lift_origin_has_an_empty_marker_token_and_no_string_id_relocation() {
    let mut nodes = Syntax::new();
    let marker = Thread::new(&mut nodes).marker("");
    let at = marker * 20;
    let word = |offset: usize| {
        u32::from_le_bytes(
            nodes.0.bytes[at + offset..at + offset + 4]
                .try_into()
                .unwrap(),
        )
    };
    assert_eq!(nodes.1.get(word(12) as usize), Some(&0));
    assert_eq!(word(16), 0);
    assert!(nodes.0.fixups.is_empty());
}
