//! Wraith vehicle ownership changes while a crew member is alive. Re-read
//! both the member's unit and its current vehicle on every test.
use super::*;
use fade::Syntax;

pub(super) const PLATFORM: &str = "vol_lakebed_a_platform";

fn member(n: &mut Syntax, id: u32, index: usize) -> usize {
    let name = n.token(
        [
            "lakebed_a_wraith_01/driver01",
            "lakebed_a_wraith_01/gunner01",
        ][index],
    );
    n.push(19, 19, 9, name, id)
}

fn occupied(n: &mut Syntax, crew: [u32; 2]) -> usize {
    let (any, mut tail) = n.typed_call(6, "or", 5);
    for (i, id) in crew.into_iter().enumerate() {
        // The gunner can occupy a child turret, or take the driver's
        // seat after a casualty. Either member can keep the task live.
        for label in ["wraith_d", "wraith_g"] {
            let (test, h) = n.typed_call(224, "vehicle_test_seat", 5);
            let (vehicle, who) = n.typed_call(339, "ai_vehicle_get", 52);
            let actor = member(n, id, i);
            let token = n.token(label);
            let seat = n.push(11, 11, 9, token, 0);
            n.0.string_id((seat * 20 + 16) as u32, label);
            let (unit, head) = n.typed_call(285, "ai_get_unit", 51);
            let occupant = member(n, id, i);
            n.link(tail, test);
            n.link(h, vehicle);
            n.link(who, actor);
            n.link(vehicle, seat);
            n.link(seat, unit);
            n.link(head, occupant);
            tail = test;
        }
    }
    any
}

// Don't interpret late AI placement or a missing vehicle as victory.
// A crew killed between placement and the first poll must still count.
pub(super) fn finish(n: &mut Syntax, tail: usize, crew: [u32; 2], delay_ticks: i16) {
    let (armed, h) = n.typed_call(5, "and", 5);
    let (complete, lhs) = n.typed_call(17, ">=", 5);
    let (spawned, arg) = n.typed_call(334, "ai_spawn_count", 7);
    let name = n.token("lakebed_a_wraith_01");
    let squad = (crew[0] >> 16) & 0x3fff;
    let source = n.push(19, 19, 9, name, squad);
    let two = n.push(7, 7, 9, u32::MAX, 2);
    n.link(h, complete);
    n.link(lhs, spawned);
    n.link(arg, source);
    n.link(spawned, two);
    let (either, head) = n.typed_call(6, "or", 5);
    let (dead, args) = n.typed_call(18, "<=", 5);
    let (living, who) = n.typed_call(326, "ai_living_count", 7);
    let actor = n.push(19, 19, 9, name, squad);
    let zero = n.push(7, 7, 9, u32::MAX, 0);
    let mounted = occupied(n, crew);
    n.link(complete, either);
    n.link(head, dead);
    n.link(args, living);
    n.link(who, actor);
    n.link(living, zero);
    n.link(dead, mounted);
    let ready = factory::wait(n, tail, armed, Some(1));
    let (empty, predicate) = n.typed_call(25, "not", 5);
    let active = occupied(n, crew);
    n.link(predicate, active);
    let finished = factory::wait(n, ready, empty, None);
    let (clear, players) = n.typed_call(25, "not", 5);
    let occupied = checkpoint::volume_test(n, (PLATFORM, 67));
    n.link(players, occupied);
    let safe = factory::wait(n, finished, clear, None);
    let shut = factory::set(n, safe, factory::LAKE_DOOR, false, 0.);
    let settled = delay(n, shut, delay_ticks);
    save(n, settled);
}
