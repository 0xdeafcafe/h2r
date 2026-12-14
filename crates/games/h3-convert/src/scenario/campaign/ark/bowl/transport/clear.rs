//! Whole-Bowl commands. The cargo pilot is independent of both drops.
//! Both reinforcement squads belong to the parent group from placement.
use super::*;
use crate::scenario::campaign::opening_threads::resident;
use h3_map::campaign::squads::ark_transport::{clear::*, hunters::DEAD};
use hunters::{action, call, depart, point};

const RIGHT: &str = "cs_b2_reinf_grunts";
const CAPTAIN: &str = "cov_b2_reinf_ft1";

#[derive(Clone, Copy)]
pub(super) struct Area {
    carrier: i16,
    pack: i16,
    grunts: i16,
    group: u32,
}
fn neck(n: &mut Syntax, ty: u16) -> usize {
    let token = n.token(NECK.0);
    n.push(56, ty, 9, token, NECK.1 as u32)
}
fn marker(n: &mut Syntax, name: &str) -> usize {
    let t = n.token(name);
    let at = n.push(11, 11, 9, t, 0);
    n.0.string_id((at * 20 + 16) as u32, name);
    at
}
fn flag(n: &mut Syntax, name: &str, slot: u32) -> usize {
    let t = n.token(name);
    n.push(5, 5, 13, t, slot)
}
fn fly(n: &mut Syntax, i: usize) -> usize {
    let pt = point(n, i);
    let radius = n.push(6, 6, 9, u32::MAX, 1f32.to_bits());
    call(n, 379, "cs_fly_to", 4, &[pt, radius])
}
impl Area {
    pub(super) fn bind(b: &squads::Bindings<'_>) -> Result<Option<Self>> {
        let Some(&carrier) = b.squads.get(&257) else {
            return Ok(None);
        };
        let bad = || invalid("unresolved Ark cargo pilot or reinforcement group");
        let pack = *b.squads.get(&258).ok_or_else(bad)?;
        let grunts = *b.squads.get(&265).ok_or_else(bad)?;
        if grunts != pack + 2 || !b.squads.contains_key(&226) {
            return Err(bad());
        }
        let group = 0x4000_0000 | *b.groups.get(&16).ok_or_else(bad)? as u32;
        Ok(Some(Self {
            carrier,
            pack,
            grunts,
            group,
        }))
    }
    pub(super) fn dispatch(self, n: &mut Syntax, tail: usize, script: u32) -> usize {
        dispatch(n, tail, self.carrier, ORDERS[0], CARRIER, script)
    }
    pub(super) fn blind(self, n: &mut Syntax, tail: usize, on: bool) -> usize {
        blind(n, tail, ORDERS[0], self.carrier as u32, on)
    }
    pub(super) fn wake(self, n: &mut Syntax, tail: usize, script: u32) -> usize {
        fade::wake(n, tail, MANAGER, script)
    }
    fn ship(self, n: &mut Syntax) -> usize {
        let pilot = ai(n, "cov_b2_phantom_bfg/pilot", member(self.carrier, 0));
        call(
            n,
            340,
            "ai_vehicle_get_from_starting_location",
            50,
            &[pilot],
        )
    }
    fn power(self, n: &mut Syntax, tail: usize, on: bool) -> usize {
        let parent = self.ship(n);
        let state = n.push(5, 5, 9, u32::MAX, u32::from(on));
        action(n, tail, 64, "object_set_phantom_power", &[parent, state])
    }
    fn flight(self, n: &mut Syntax, progress: u32, combat: u32) -> usize {
        let (root, head) = n.typed_call(0, "begin", 4);
        let tail = unary(n, head, 448, "cs_enable_pathfinding_failsafe", 5, 1);
        let tail = unary(n, tail, 443, "cs_enable_moving", 5, 0);
        let tail = unary(n, tail, 442, "cs_enable_looking", 5, 0);
        let tail = unary(n, tail, 441, "cs_enable_targeting", 5, 0);
        let name = neck(n, 56);
        let create = action(n, tail, 46, "object_create", &[name]);
        let ship = self.ship(n);
        let cargo = marker(n, MARKERS[0]);
        let child = neck(n, 50);
        let joint = marker(n, MARKERS[1]);
        let attach = action(
            n,
            create,
            74,
            "objects_attach",
            &[ship, cargo, child, joint],
        );
        let power = self.power(n, attach, true);
        let slow = unary(n, power, 406, "cs_vehicle_speed", 6, 0.3f32.to_bits());
        // The flight commands are inside the sleep condition. Even an
        // already active encounter requires a complete p7 → p8 pass.
        let a = fly(n, 8);
        let b = fly(n, 9);
        let cave = compare(n, 17, ">=", SECOND_PROGRESS, progress, 7, 20);
        let active = flag(n, BOWL_COMBAT, combat);
        let both = call(n, 5, "and", 5, &[cave, active]);
        let cycle = call(n, 0, "begin", 5, &[a, b, both]);
        let ready = poll(n, slow, cycle, None);
        let fast = unary(n, ready, 406, "cs_vehicle_speed", 6, 1f32.to_bits());
        let drop = fly(n, 7);
        n.link(fast, drop);
        let parent = self.ship(n);
        let child = neck(n, 50);
        let detach = action(n, drop, 76, "objects_detach", &[parent, child]);
        let off = self.power(n, detach, false);
        depart(n, off, self.carrier, ORDERS[0]);
        root
    }
    fn manager(self, n: &mut Syntax, hold: u32) -> usize {
        let (root, head) = n.typed_call(0, "begin", 4);
        let mut tail = resident(n, head, 10);
        for (id, name, command, slot) in [
            (self.pack, ORDERS[1], HOLD, hold),
            (self.pack + 1, CAPTAIN, HOLD, hold),
            (self.grunts, ORDERS[2], RIGHT, hold + 1),
        ] {
            let place = squads::place_count(n, id, name, None);
            n.link(tail, place);
            let who = ai(n, name, id as u32);
            let t = n.token(command);
            let script = n.push(21, 21, 9, t, slot);
            tail = action(n, place, 365, "cs_run_command_script", &[who, script]);
        }
        root
    }
    fn hold(self, n: &mut Syntax, progress: u32, dead: u32, pack: bool) -> usize {
        let (root, head) = n.typed_call(0, "begin", 4);
        let tail = unary(n, head, 443, "cs_enable_moving", 5, 0);
        let tail = unary(n, tail, 442, "cs_enable_looking", 5, 1);
        let tail = unary(n, tail, 441, "cs_enable_targeting", 5, 1);
        // An injury to either fireteam weakens the source squad. The
        // other Grunts have an independent strength check.
        let hurt = if pack {
            let pool = weak(n, self.pack, ORDERS[1]);
            let captain = weak(n, self.pack + 1, CAPTAIN);
            call(n, 6, "or", 5, &[pool, captain])
        } else {
            weak(n, self.grunts, ORDERS[2])
        };
        let base = compare(n, 17, ">=", SECOND_PROGRESS, progress, 7, 27);
        let dead = flag(n, DEAD, dead);
        let any = call(n, 6, "or", 5, &[hurt, base, dead]);
        poll(n, tail, any, None);
        root
    }
    pub(super) fn append(
        self,
        n: &mut Syntax,
        defs: &mut Vec<(&'static str, u16, usize)>,
        progress: u32,
        combat: u32,
        first: u32,
    ) {
        // The globals after combat are charge, Hunter arrival and death.
        let dead = combat + 3;
        defs.push((CARRIER, 5, self.flight(n, progress, combat)));
        defs.push((MANAGER, 1, self.manager(n, first + 2)));
        defs.push((HOLD, 5, self.hold(n, progress, dead, true)));
        defs.push((RIGHT, 5, self.hold(n, progress, dead, false)));
    }
    pub(super) fn finish(self, n: &mut Syntax, globals: &mut Block, tail: usize) -> Result<()> {
        let few = query(n, self.group, "gr_cov_b2", Some(2));
        let ready = poll(n, tail, few, None);
        let none = query(n, self.group, "gr_cov_b2", Some(0));
        let clear = bounded(n, ready, none, Some(30), Some(28800));
        mark(n, globals, clear, FINISHED)?;
        Ok(())
    }
}
