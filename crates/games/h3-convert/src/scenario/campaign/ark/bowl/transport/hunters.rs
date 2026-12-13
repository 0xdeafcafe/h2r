//! Two real pilot command threads share one set of scenario points.
//! Only the Hunter carrier uses the five central cargo masks.
use super::*;
use h3_map::campaign::squads::ark_transport::hunters::*;

fn call(n: &mut Syntax, op: u16, name: &str, ty: u16, args: &[usize]) -> usize {
    let (id, mut head) = n.typed_call(op, name, ty);
    for &arg in args {
        n.link(head, arg);
        head = arg;
    }
    id
}
fn action(n: &mut Syntax, prev: usize, op: u16, name: &str, args: &[usize]) -> usize {
    let node = call(n, op, name, 4, args);
    n.link(prev, node);
    node
}

fn point(n: &mut Syntax, i: usize) -> usize {
    let name = n.token(&format!("{SET}/{}", POINTS[i]));
    n.push(28, 28, 9, name, 0x1_0000 | i as u32)
}
fn fly(n: &mut Syntax, tail: usize, i: usize) -> usize {
    let pt = point(n, i);
    action(n, tail, 378, "cs_fly_to", &[pt])
}
fn player(n: &mut Syntax, slot: u32) -> usize {
    let list = call(n, 28, "players", 31, &[]);
    let i = n.push(7, 7, 9, u32::MAX, slot);
    call(n, 37, "list_get", 50, &[list, i])
}
pub(super) fn depart(n: &mut Syntax, tail: usize, squad: i16, name: &str) {
    let mut tail = fly(n, tail, 2);
    // The source checks all four player units separately after reaching
    // p1, regardless of whether a player is mounted on this vehicle.
    for index in 0..4 {
        let token = n.token(EXIT.0);
        let volume = n.push(13, 13, 9, token, EXIT.1 as u32);
        let who = player(n, index);
        let inside = call(n, 32, "volume_test_object", 5, &[volume, who]);
        let who = player(n, index);
        let unit = call(n, 24, "unit", 51, &[who]);
        let kill = call(n, 196, "unit_kill", 4, &[unit]);
        tail = action(n, tail, 2, "if", &[inside, kill]);
    }
    let second = fly(n, tail, 3);
    let last = fly(n, second, 4);
    let squad = ai(n, name, squad as u32);
    action(n, last, 297, "ai_erase", &[squad]);
}

#[derive(Clone, Copy)]
pub(super) struct Hunters {
    pilot: i16,
    riders: [i16; 2],
    group: u32,
}
impl Hunters {
    pub(super) fn bind(rows: &squads::Bindings<'_>) -> Result<Option<Self>> {
        let Some(&pilot) = rows.squads.get(&226) else {
            return Ok(None);
        };
        let bad = || invalid("missing Ark Hunter or group");
        let riders = [
            *rows.squads.get(&196).ok_or_else(bad)?,
            *rows.squads.get(&219).ok_or_else(bad)?,
        ];
        let group = 0x4000_0000 | *rows.groups.get(&20).ok_or_else(bad)? as u32;
        Ok(Some(Self {
            pilot,
            riders,
            group,
        }))
    }
    fn pilot(self, n: &mut Syntax) -> usize {
        ai(n, "cov_b2_hunter_phantom/pilot", member(self.pilot, 0))
    }
    fn ship(self, n: &mut Syntax) -> usize {
        let pilot = self.pilot(n);
        call(
            n,
            340,
            "ai_vehicle_get_from_starting_location",
            50,
            &[pilot],
        )
    }
    fn power(self, n: &mut Syntax, tail: usize, on: bool) -> usize {
        let vehicle = self.ship(n);
        let state = n.push(5, 5, 9, u32::MAX, u32::from(on));
        action(n, tail, 64, "object_set_phantom_power", &[vehicle, state])
    }
    fn seat(n: &mut Syntax, index: usize) -> usize {
        let token = n.token(CARGO[index].0);
        n.push(12, 12, 9, token, 0x1_0000 | (SEATS.len() + index) as u32)
    }
    // The helper is a blocking call. The second Hunter is not created
    // until the first helper has powered the cargo beam down.
    fn trickle(self, n: &mut Syntax, tail: usize, i: usize) -> usize {
        let name = HUNTERS[i + 1];
        let squad = self.riders[i];
        let place = squads::place_count(n, squad, name, None);
        n.link(tail, place);
        let vehicle = self.ship(n);
        let seat = Self::seat(n, 0);
        let target = ai(n, name, squad as u32);
        let units = call(n, 331, "ai_actors", 31, &[target]);
        let load = action(n, place, 232, "vehicle_load_magic", &[vehicle, seat, units]);
        let ready = delay(n, load, 1);
        let mut tail = self.power(n, ready, true);
        for (index, ticks) in [15, 15, 60, 60].into_iter().enumerate() {
            let vehicle = self.ship(n);
            let seat = Self::seat(n, index + 1);
            let drop = action(n, tail, 233, "vehicle_unload", &[vehicle, seat]);
            tail = delay(n, drop, ticks);
        }
        self.power(n, tail, false)
    }
    fn command(self, n: &mut Syntax, globals: &mut Block) -> Result<usize> {
        let (start, head) = n.typed_call(0, "begin", 4);
        let enable = unary(n, head, 448, "cs_enable_pathfinding_failsafe", 5, 1);
        let first = fly(n, enable, 5);
        let boost = unary(n, first, 437, "cs_vehicle_boost", 5, 1);
        let approach = fly(n, boost, 6);
        let brake = unary(n, approach, 437, "cs_vehicle_boost", 5, 0);
        let hover = point(n, 0);
        let facing = point(n, 1);
        let radius = n.push(6, 6, 9, u32::MAX, 1f32.to_bits());
        let arrived = action(
            n,
            brake,
            381,
            "cs_fly_to_and_face",
            &[hover, facing, radius],
        );
        let placed = mark(n, globals, arrived, PLACED)?;
        let pause = delay(n, placed, 30);
        let a = self.trickle(n, pause, 0);
        let b = self.trickle(n, a, 1);
        let pause = delay(n, b, 45);
        let away = fly(n, pause, 10);
        depart(n, away, self.pilot, HUNTERS[0]);
        Ok(start)
    }
    pub(super) fn install(
        self,
        n: &mut Syntax,
        globals: &mut Block,
        charge: usize,
        script: u32,
    ) -> Result<usize> {
        let slot = (globals.bytes.len() / 0x28) as u32;
        let command = self.command(n, globals)?;
        let run = dispatch(n, charge, self.pilot, HUNTERS[0], DROP, script);
        let pause = delay(n, run, 1);
        let pilot = self.pilot(n);
        let yes = n.push(5, 5, 9, u32::MAX, 1);
        let protect = action(n, pause, 293, "ai_cannot_die", &[pilot, yes]);
        let pilot = self.pilot(n);
        let vehicles = call(n, 339, "ai_vehicle_get", 31, &[pilot]);
        let protect = action(n, protect, 90, "object_cannot_take_damage", &[vehicles]);
        let checkpoint = |n: &mut Syntax, tail: usize, limit: u32| {
            let safe = call(n, 585, "game_safe_to_save", 5, &[]);
            let wait = bounded(n, tail, safe, Some(30), Some(limit));
            save(n, wait)
        };
        let saved = checkpoint(n, protect, 450);
        let token = n.token(PLACED);
        let delivered = n.push(5, 5, 13, token, slot);
        let lost = query(n, self.pilot as u32, HUNTERS[0], Some(0));
        let either = call(n, 6, "or", 5, &[delivered, lost]);
        let ready = poll(n, saved, either, None);
        let grace = delay(n, ready, 300);
        let one = query(n, self.group, "gr_cov_b2_hunters", Some(1));
        let last = poll(n, grace, one, Some(10));
        let none = query(n, self.group, "gr_cov_b2_hunters", Some(0));
        let clear = poll(n, last, none, None);
        let dead = mark(n, globals, clear, DEAD)?;
        checkpoint(n, dead, 150);
        // The wider group also holds the BFG carrier and both optional
        // reinforcements. Its two clearance tests need those bindings.
        Ok(command)
    }
}
