//! The exit prompt and the physical Room A order share one population wait.
//! The surviving Flood keep their squads and disposal group.
use super::*;
use fade::Syntax;
use h3_map::campaign::squads::WorkertownExit;

const MARKER: &str = "cs_wt_navpoint_end";
const FLAG: &str = "nav_workertown_end";
const EXIT: &str = "sc_wt_disperse";

fn control(n: &mut Syntax, slot: u32, positive: bool) -> usize {
    let (op, name) = if positive { (17, ">=") } else { (18, "<=") };
    let (test, args) = n.typed_call(op, name, 5);
    let t = n.token(WH_CONTROL);
    let control = n.push(7, 7, 13, t, slot);
    let threshold = n.push(7, 7, 9, u32::MAX, u32::from(positive));
    n.link(args, control);
    n.link(control, threshold);
    test
}

fn flag(n: &mut Syntax, plan: &WorkertownExit) -> usize {
    let token = n.token(FLAG);
    n.push(14, 14, 9, token, plan.flag as u32)
}

fn marker(n: &mut Syntax, plan: &WorkertownExit, on: bool) -> usize {
    let (op, name) = if on {
        (638, "activate_team_nav_point_flag")
    } else {
        (642, "deactivate_team_nav_point_flag")
    };
    let (call, mut head) = n.typed_call(op, name, 4);
    if on {
        // H3 has no style operand. H2 uses its default navigation glyph.
        let token = n.token("default");
        let style = n.push(27, 27, 9, token, 0);
        n.link(head, style);
        head = style;
    }
    let token = n.token("player");
    let player = n.push(45, 45, 9, token, 0xffff_0001);
    let target = flag(n, plan);
    n.link(head, player);
    n.link(player, target);
    if on {
        let offset = n.push(6, 6, 9, u32::MAX, 0.55f32.to_bits());
        n.link(target, offset);
    }
    call
}

fn section(n: &mut Syntax, op: u16, name: &str) -> usize {
    let (test, args) = n.typed_call(op, name, 5);
    let (current, _) = n.typed_call(510, "structure_bsp_index", 7);
    let joined = n.push(7, 7, 9, u32::MAX, 1);
    n.link(args, current);
    n.link(current, joined);
    test
}

fn dispatch(n: &mut Syntax, tail: usize, slot: u32, group: i16) {
    // The source can release before the shared graph is resident. The marker
    // thread must remain free to guide the player through that crossing.
    let active = section(n, 17, ">=");
    let wait = waves::wait(n, active, 1, None);
    let (branch, head) = n.typed_call(2, "if", 4);
    let (guard, tests) = n.typed_call(5, "and", 5);
    let joined = section(n, 13, "=");
    let (room, lhs) = n.typed_call(18, "<=", 5);
    let token = n.token(WH_CONTROL);
    let wh = n.push(7, 7, 13, token, slot);
    let last = n.push(7, 7, 9, u32::MAX, 3);
    let (send, args) = n.typed_call(333, "ai_set_orders", 4);
    let token = n.token("gr_wt_flood");
    let survivors = n.push(19, 19, 9, token, 0x4000_0000 | group as u32);
    let token = n.token(order::NAME);
    let target = n.push(23, 23, 9, token, 0xffff_0000);
    n.link(tail, wait);
    n.link(wait, branch);
    n.link(head, guard);
    n.link(tests, joined);
    n.link(joined, room);
    n.link(lhs, wh);
    n.link(wh, last);
    n.link(guard, send);
    n.link(args, survivors);
    n.link(survivors, target);
}

pub(super) fn append(
    n: &mut Syntax,
    scripts: &mut Block,
    previous: usize,
    group: i16,
    slot: u32,
    plan: &WorkertownExit,
    ordered: bool,
) -> Result<()> {
    let (prompt, head) = n.typed_call(0, "begin", 4);
    let entered = control(n, slot, true);
    let delay = waves::wait(n, entered, 1, Some(plan.timeout));
    let (branch, condition) = n.typed_call(2, "if", 4);
    let outside = control(n, slot, false);
    let (show, args) = n.typed_call(0, "begin", 4);
    let on = marker(n, plan, true);
    n.link(head, delay);
    n.link(delay, branch);
    n.link(condition, outside);
    n.link(outside, show);
    n.link(args, on);

    let (done, first) = n.typed_call(6, "or", 5);
    let (near, lhs) = n.typed_call(18, "<=", 5);
    let (distance, who) = n.typed_call(115, "objects_distance_to_flag", 6);
    let (players, _) = n.typed_call(28, "players", 31);
    let target = flag(n, plan);
    let radius = n.push(6, 6, 9, u32::MAX, 1f32.to_bits());
    let entered = control(n, slot, true);
    n.link(first, near);
    n.link(lhs, distance);
    n.link(who, players);
    n.link(players, target);
    n.link(distance, radius);
    n.link(near, entered);
    let wait = waves::wait(n, done, 1, None);
    let off = marker(n, plan, false);
    n.link(on, wait);
    n.link(wait, off);
    let prompt = factory_arm::dormant(scripts, MARKER, prompt)?;

    let (disperse, head) = n.typed_call(0, "begin", 4);
    let (test, lhs) = n.typed_call(18, "<=", 5);
    let (count, who) = n.typed_call(326, "ai_living_count", 7);
    let token = n.token("gr_wt_flood");
    let members = n.push(19, 19, 9, token, 0x4000_0000 | group as u32);
    let limit = n.push(7, 7, 9, u32::MAX, plan.limit as u32);
    n.link(lhs, count);
    n.link(who, members);
    n.link(count, limit);
    let wait = waves::wait(n, test, plan.period, None);
    n.link(head, wait);
    let tail = fade::wake(n, wait, MARKER, prompt);
    if ordered {
        dispatch(n, tail, slot, group);
    }
    let index = factory_arm::dormant(scripts, EXIT, disperse)?;
    fade::wake(n, previous, EXIT, index);
    Ok(())
}
