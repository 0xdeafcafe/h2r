//! The command belongs to the passenger Phantom's pilot. Its riders
//! join group 17 through group 18. The pilot belongs to neither count.
use super::*;
mod clear;
mod hunters;
use h3_map::campaign::squads::ark_transport::{CHARGE, COMMAND, SEATS, SQUADS};

#[derive(Clone, Copy)]
pub(super) struct Transport {
    pilot: i16,
    area: Option<clear::Area>,
    hunters: Option<hunters::Hunters>,
    front: i16,
    rear: i16,
    initial: u32,
    passengers: u32,
    captain: u32,
}
fn ai(n: &mut Syntax, name: &str, id: u32) -> usize {
    let token = n.token(name);
    n.push(19, 19, 9, token, id)
}
fn member(id: i16, start: i16) -> u32 {
    0xc000_0000 | ((id as u32) << 16) | start as u32
}

pub(super) fn blind(n: &mut Syntax, tail: usize, name: &str, target: u32, state: bool) -> usize {
    let (call, args) = n.typed_call(303, "ai_set_blind", 4);
    let target = ai(n, name, target);
    let yes = n.push(5, 5, 9, u32::MAX, u32::from(state));
    n.link(tail, call);
    n.link(args, target);
    n.link(target, yes);
    call
}

fn dispatch(
    n: &mut Syntax,
    tail: usize,
    squad: i16,
    name: &str,
    command: &str,
    script: u32,
) -> usize {
    let place = squads::place_count(n, squad, name, None);
    let (run, head) = n.typed_call(365, "cs_run_command_script", 4);
    let who = ai(n, &format!("{name}/pilot"), member(squad, 0));
    let t = n.token(command);
    let order = n.push(21, 21, 9, t, script);
    n.link(tail, place);
    n.link(place, run);
    n.link(head, who);
    n.link(who, order);
    run
}
fn weak(n: &mut Syntax, id: i16, name: &str) -> usize {
    let (lt, head) = n.typed_call(16, "<", 5);
    let (strength, args) = n.typed_call(328, "ai_strength", 6);
    let who = ai(n, name, id as u32);
    let full = n.push(6, 6, 9, u32::MAX, 1f32.to_bits());
    n.link(head, strength);
    n.link(args, who);
    n.link(strength, full);
    lt
}
impl Transport {
    pub(super) fn rows(self) -> usize {
        if self.area.is_some() {
            9
        } else if self.hunters.is_some() {
            6
        } else {
            3
        }
    }
    pub(super) fn bind(bindings: &squads::Bindings<'_>) -> Result<Option<Self>> {
        let Some(&pilot) = bindings.squads.get(&222) else {
            return Ok(None);
        };
        let bad = || invalid("unresolved Ark pilot, passenger or Captain");
        let front = *bindings.squads.get(&223).ok_or_else(bad)?;
        let rear = *bindings.squads.get(&224).ok_or_else(bad)?;
        let group = |i| {
            bindings
                .groups
                .get(&i)
                .map(|v| 0x4000_0000 | *v as u32)
                .ok_or_else(bad)
        };
        let captain = member(front, *bindings.starts.get(&(223, 1, 0)).ok_or_else(bad)?);
        Ok(Some(Self {
            pilot,
            area: clear::Area::bind(bindings)?,
            hunters: hunters::Hunters::bind(bindings)?,
            front,
            rear,
            initial: group(17)?,
            passengers: group(18)?,
            captain,
        }))
    }
    fn pilot(self, n: &mut Syntax) -> usize {
        ai(n, "cov_b2_phantom/pilot", member(self.pilot, 0))
    }
    pub(super) fn dispatch(self, n: &mut Syntax, tail: usize, script: u32) -> usize {
        dispatch(n, tail, self.pilot, SQUADS[0], COMMAND, script)
    }
    pub(super) fn blind_pilot(self, n: &mut Syntax, tail: usize, on: bool) -> usize {
        let tail = blind(n, tail, SQUADS[0], self.pilot as u32, on);
        self.area.map_or(tail, |area| area.blind(n, tail, on))
    }
    pub(super) fn carrier(self, n: &mut Syntax, tail: usize, script: u32) -> usize {
        self.area
            .map_or(tail, |area| area.dispatch(n, tail, script))
    }
    pub(super) fn wake(self, n: &mut Syntax, tail: usize, script: u32) -> usize {
        self.area.map_or(tail, |area| area.wake(n, tail, script))
    }
    pub(super) fn append_area(
        self,
        n: &mut Syntax,
        definitions: &mut Vec<(&'static str, u16, usize)>,
        progress: u32,
        combat: u32,
        first: u32,
    ) {
        if let Some(area) = self.area {
            area.append(n, definitions, progress, combat, first);
        }
    }
    pub(super) fn blind_riders(self, n: &mut Syntax, tail: usize, on: bool) -> usize {
        blind(n, tail, "gr_cov_b2_initial_right", self.passengers, on)
    }
    fn transfer(
        self,
        n: &mut Syntax,
        tail: usize,
        bank: usize,
        rider: Option<(i16, &str)>,
    ) -> usize {
        let (call, head) = if rider.is_some() {
            n.typed_call(345, "ai_vehicle_enter_immediate", 4)
        } else {
            n.typed_call(233, "vehicle_unload", 4)
        };
        let (ship, args) = n.typed_call(
            340,
            "ai_vehicle_get_from_starting_location",
            if rider.is_some() { 51 } else { 50 },
        );
        let pilot = self.pilot(n);
        let t = n.token(SEATS[bank].0);
        let mask = n.push(12, 12, 9, t, 0x0001_0000 | bank as u32);
        n.link(tail, call);
        if let Some((id, name)) = rider {
            let squad = ai(n, name, id as u32);
            n.link(head, squad);
            n.link(squad, ship);
        } else {
            n.link(head, ship)
        }
        n.link(args, pilot);
        n.link(ship, mask);
        call
    }
    pub(super) fn command(self, n: &mut Syntax, progress: u32, combat: u32) -> usize {
        let (start, head) = n.typed_call(0, "begin", 4);
        let hold = unary(n, head, 443, "cs_enable_moving", 5, 0);
        let hold = unary(n, hold, 442, "cs_enable_looking", 5, 0);
        let hold = unary(n, hold, 441, "cs_enable_targeting", 5, 0);
        // The front has four compulsory starts. The rear has two of
        // three, plus its distinct two-of-two Heroic fireteam.
        let front = squads::place_count(n, self.front, SQUADS[1], None);
        n.link(hold, front);
        let (branch, test) = squads::heroic(n);
        n.link(front, branch);
        let extra = squads::place_count(n, self.rear, SQUADS[2], None);
        n.link(test, extra);
        let common = "cov_b2_brutes_0_ft1";
        let rear = squads::place_count(n, self.rear + 1, common, None);
        n.link(branch, rear);
        let wait = delay(n, rear, 1);
        let (branch, test) = squads::heroic(n);
        n.link(wait, branch);
        self.transfer(n, test, 0, Some((self.rear, SQUADS[2])));
        let load = self.transfer(n, branch, 0, Some((self.rear + 1, common)));
        let load = self.transfer(n, load, 1, Some((self.front, SQUADS[1])));

        let (either, args) = n.typed_call(6, "or", 5);
        let cave = compare(n, 17, ">=", SECOND_PROGRESS, progress, 7, 20);
        n.link(args, cave);
        let front = weak(n, self.front, SQUADS[1]);
        let rear = weak(n, self.rear + 1, common);
        // An unplaced squad has strength zero. Never sample the extra
        // row as part of the rear squad on Easy or Normal.
        let (both, args) = n.typed_call(5, "and", 5);
        let hard = squads::heroic_test(n);
        let extra = weak(n, self.rear, SQUADS[2]);
        n.link(cave, front);
        n.link(front, rear);
        n.link(rear, both);
        n.link(args, hard);
        n.link(hard, extra);
        let ready = poll(n, load, either, None);
        let (both, args) = n.typed_call(5, "and", 5);
        let exit = compare(n, 17, ">=", SECOND_PROGRESS, progress, 7, 25);
        let (visible, head) = n.typed_call(112, "objects_can_see_object", 5);
        let (players, _) = n.typed_call(28, "players", 31);
        let (object, who) = n.typed_call(284, "ai_get_object", 50);
        let pilot = self.pilot(n);
        let angle = n.push(6, 6, 9, u32::MAX, 30f32.to_bits());
        n.link(args, exit);
        n.link(exit, visible);
        n.link(head, players);
        n.link(players, object);
        n.link(who, pilot);
        n.link(object, angle);
        let drop = bounded(n, ready, both, Some(30), Some(300));
        let back = self.transfer(n, drop, 0, None);
        let wait = delay(n, back, 15);
        let front = self.transfer(n, wait, 1, None);
        let wait = delay(n, front, 60);
        let token = n.token(BOWL_COMBAT);
        let active = n.push(5, 5, 13, token, combat);
        let depart = bounded(n, wait, active, Some(30), Some(300));
        hunters::depart(n, depart, self.pilot, SQUADS[0]);
        start
    }
    pub(super) fn population(
        self,
        n: &mut Syntax,
        globals: &mut Block,
        tail: usize,
        progress: u32,
        pack: i16,
        next: u32,
    ) -> Result<Option<usize>> {
        let mut tail = self.blind_pilot(n, tail, false);
        for limit in [7, 6] {
            let (either, head) = n.typed_call(6, "or", 5);
            let mut link = head;
            if limit == 6 {
                let (both, args) = n.typed_call(5, "and", 5);
                let first = query(n, member(pack + 1, 0), "cov_b2_pack/brute", Some(0));
                let second = query(n, self.captain, "cov_b2_grunts_0/brute", Some(0));
                n.link(head, both);
                n.link(args, first);
                n.link(first, second);
                link = both;
            }
            let few = query(n, self.initial, "gr_cov_b2_initial", Some(limit));
            let base = compare(n, 17, ">=", SECOND_PROGRESS, progress, 7, 27);
            n.link(link, few);
            n.link(few, base);
            tail = poll(n, tail, either, (limit == 7).then_some(10));
        }
        let charge = mark(n, globals, tail, CHARGE)?;
        let Some(hunters) = self.hunters else {
            return Ok(None);
        };
        let (command, saved) = hunters.install(n, globals, charge, next)?;
        if let Some(area) = self.area {
            area.finish(n, globals, saved)?;
        }
        Ok(Some(command))
    }
}
