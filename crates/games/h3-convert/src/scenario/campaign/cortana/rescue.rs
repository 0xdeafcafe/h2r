//! Run the rescue from the prison's authored shield, with a separate
//! mission-thread wait for the return volume. Both are live HS waits.
use super::super::{
    FLAGS, invalid, name32,
    opening_threads::{delay, require_object, require_scenery_or_crate, table, word},
};
use super::{Block, Result, checkpoint, fade, save, title_checkpoint};
use crate::scenario::{CONTROL_PLACEMENT, CONTROLS, SCENERY_PLACEMENT, object_type, placement};
use fade::Syntax;
use h3_map::campaign::scripts::cortana::rescue::*;
use map::scenario_layout::{BlockKind, OBJECT_NAME_STRIDE, OBJECT_NAMES, block};

mod extraction;
mod overload;

/// Require auto-spawning placements with the correct reverse binding.
/// A retained name by itself does not imply its source tag converted.
pub(super) fn bind(root: &mut Block, refs: &mut h1_store::Refs, plan: &Rescue) -> Result<()> {
    let stride = OBJECT_NAME_STRIDE as usize;
    let names = table(root, OBJECT_NAMES, stride)?;
    for (index, name, kind, at, width) in [
        (
            plan.prison,
            PRISON,
            object_type::SCENERY,
            block(BlockKind::Scenery).offset,
            SCENERY_PLACEMENT,
        ),
        (
            plan.control,
            CONTROL,
            object_type::CONTROL,
            CONTROLS,
            CONTROL_PLACEMENT,
        ),
        (
            plan.pylon,
            PYLON,
            object_type::CONTROL,
            CONTROLS,
            CONTROL_PLACEMENT,
        ),
    ] {
        require_object(root, index, name, kind)?;
        let row = usize::from(word(names, index * stride + 0x22));
        let placed = table(root, at, width)?
            .chunks_exact(width)
            .nth(row)
            .ok_or_else(|| invalid(format!("missing placement for {name}")))?;
        if word(placed, placement::NAME) as usize != index
            || word(placed, placement::FLAGS) & 0x41 != 0
        {
            return Err(invalid(format!("unavailable Cortana target {name}")));
        }
    }
    let flags = table(root, FLAGS, 0x38)?;
    for (g, group) in plan.flags.iter().enumerate() {
        for (i, &index) in group.iter().enumerate() {
            let name = format!("{}\0", flag_name(g, i));
            if !flags
                .chunks_exact(0x38)
                .nth(index)
                .is_some_and(|r| r[4..].starts_with(name.as_bytes()))
            {
                return Err(invalid("mismatched Cortana transfer flag"));
            }
        }
    }
    if plan.escape.is_some() {
        extraction::bind(root)?;
    }
    overload::bind(root, refs, &plan.reactor)
}

fn literal(n: &mut Syntax, parent: usize, ty: u16, value: u32) -> usize {
    let arg = n.push(ty, ty, 9, u32::MAX, value);
    n.link(parent, arg);
    arg
}

fn call(n: &mut Syntax, tail: usize, op: u16, name: &str) -> (usize, usize) {
    let c = n.typed_call(op, name, 4);
    n.link(tail, c.0);
    c
}

fn target(n: &mut Syntax, head: usize, name: &str, index: usize) -> usize {
    let token = n.token(name);
    let obj = if name == PYLON {
        n.push(60, 54, 9, token, index as u32)
    } else {
        n.push(56, 50, 9, token, index as u32)
    };
    n.link(head, obj);
    obj
}

fn mark(n: &mut Syntax, tail: usize, which: usize, slot: u32) -> usize {
    let (set, head) = call(n, tail, 4, "set");
    let name = n.token(STATE[which]);
    let left = n.push(u16::MAX, 5, 13, name, slot + which as u32);
    n.link(head, left);
    literal(n, left, 5, 1);
    set
}

fn protect(n: &mut Syntax, tail: usize, on: bool) -> usize {
    let (op, name) = if on {
        (90, "object_cannot_take_damage")
    } else {
        (91, "object_can_take_damage")
    };
    let (cmd, head) = call(n, tail, op, name);
    let (players, _) = n.typed_call(28, "players", 31);
    n.link(head, players);
    cmd
}

// Preserve the four distinct cutscene flags. Empty list slots never
// receive a teleport, including when restoring a solo checkpoint.
fn relocate(n: &mut Syntax, mut tail: usize, src: &Rescue, group: usize) -> usize {
    for (i, &index) in src.flags[group].iter().enumerate() {
        let (branch, condition) = call(n, tail, 2, "if");
        let (present, head) = n.typed_call(15, ">", 5);
        let (count, arg) = n.typed_call(38, "list_count", 7);
        let (players, _) = n.typed_call(28, "players", 31);
        n.link(condition, present);
        n.link(head, count);
        n.link(arg, players);
        literal(n, count, 7, i as u32);
        let (_, target) = call(n, present, 105, "object_teleport");
        let (player, head) = n.typed_call(37, "list_get", 50);
        let (players, _) = n.typed_call(28, "players", 31);
        n.link(target, player);
        n.link(head, players);
        literal(n, players, 7, i as u32);
        let name = n.token(&flag_name(group, i));
        let flag = n.push(14, 14, 9, name, index as u32);
        n.link(player, flag);
        tail = branch;
    }
    tail
}

fn handoff(
    n: &mut Syntax,
    src: &Rescue,
    timing: &fade::Transition,
    state: u32,
    first: u32,
    bridge: bool,
) -> usize {
    let (script, head) = n.typed_call(0, "begin", 4);
    let (wait, predicate) = call(n, head, 21, "sleep_until");
    // Halo 2 returns -1 for an absent object. Only the depleted value
    // satisfies the source <= 0 condition for a real shield.
    let (zero, head) = n.typed_call(13, "=", 5);
    let (shield, arg) = n.typed_call(70, "object_get_shield", 6);
    n.link(predicate, zero);
    n.link(head, shield);
    target(n, arg, PRISON, src.prison);
    literal(n, shield, 6, 0);
    literal(n, zero, 7, src.interval as u32);
    let (destroy, head) = call(n, wait, 52, "object_destroy");
    target(n, head, CONTROL, src.control);
    let shut = mark(n, destroy, 0, state);
    let mut tail = delay(n, shut, src.delay);
    tail = protect(n, tail, true);
    let (black, mut arg) = call(n, tail, 553, "fade_out");
    for ty in [6, 6, 6, 7] {
        arg = literal(n, arg, ty, 0);
    }
    let (disable, head) = call(n, black, 474, "player_enable_input");
    literal(n, head, 5, 0);
    tail = relocate(n, disable, src, 0);
    tail = delay(n, tail, 1);
    if bridge {
        tail = fade::wake(n, tail, RETURN_SCRIPT, first + 5);
    }
    tail = delay(n, tail, 1);
    let (destroy, head) = call(n, tail, 52, "object_destroy");
    target(n, head, PRISON, src.prison);
    // The return flags and the second title delimit the gameplay
    // handoff. No invented duration for the cinematic or dialogue.
    tail = delay(n, destroy, 5);
    tail = delay(n, tail, 5);
    tail = relocate(n, tail, src, 1);
    for _ in 0..3 {
        tail = delay(n, tail, 1);
    }
    tail = mark(n, tail, 1, state);
    tail = fade::append_handoff(n, tail, timing);
    tail = protect(n, tail, false);
    tail = fade::wake(n, tail, SCRIPTS[1], first + 1);
    fade::wake(n, tail, SCRIPTS[2], first + 2);
    script
}

/// Insert the wake between the Inner Sanctum entry save and its first
/// objective, and continue the mission independently of that objective.
#[allow(clippy::too_many_arguments)]
pub(super) fn append(
    n: &mut Syntax,
    globals: &mut Block,
    definitions: &mut Vec<(&'static str, u16, usize)>,
    entry: usize,
    mission: usize,
    src: &Rescue,
    return_slot: Option<u16>,
    timing: &fade::Transition,
    waits: &[Vec<i16>; 2],
    names: &[&str],
) -> Result<usize> {
    let state = (globals.bytes.len() / 0x28) as u32;
    for name in STATE {
        let at = globals.bytes.len();
        globals.bytes.resize(at + 0x28, 0);
        name32(globals, at, name)?;
        let init = n.push(5, 5, 9, u32::MAX, 0);
        globals
            .put_u16(at + 0x20, 5)
            .put_u32(at + 0x24, fade::datum(init));
    }
    let first = definitions.len() as u32 + 1;
    let armed = fade::wake(n, entry, SCRIPTS[0], first);
    let rescue = handoff(n, src, timing, state, first, return_slot.is_some());
    let (title, head) = n.typed_call(0, "begin", 4);
    title_checkpoint(n, head, waits);
    let (clear, head) = n.typed_call(752, "objectives_finish_up_to", 4);
    literal(n, head, 8, 0);
    if names.get(src.enter.volume) != Some(&RETURN) {
        return Err(invalid("missing Cortana return volume"));
    }
    let (wait, head) = call(n, mission, 21, "sleep_until");
    let (and, args) = n.typed_call(5, "and", 5);
    let token = n.token(STATE[1]);
    let rescued = n.push(5, 5, 13, token, state + 1);
    let volume = checkpoint::volume_test(n, (RETURN, src.enter.volume as u16));
    n.link(head, and);
    n.link(args, rescued);
    n.link(rescued, volume);
    literal(n, and, 7, src.enter.interval as u32);
    let mission = fade::wake(n, wait, SCRIPTS[3], first + 3);
    let (back, head) = n.typed_call(0, "begin", 4);
    let mut tail = save(n, head);
    for _ in 0..2 {
        tail = delay(n, tail, 2);
    }
    let tail = overload::barriers(n, tail);
    let (power, head) = call(n, tail, 254, "device_set_power");
    let arg = target(n, head, PYLON, src.pylon);
    literal(n, arg, 6, 1f32.to_bits());
    let blown = (globals.bytes.len() / 0x28) as u32;
    let escape = overload::emit(n, globals, power, src, first + 4)?;
    definitions.extend(
        SCRIPTS
            .into_iter()
            .zip([rescue, title, clear, back])
            .map(|(name, root)| (name, 1, root)),
    );
    definitions.push(("objective_3_set", 1, escape));
    // Outbound automatic rows only match retired origins. The second
    // return switch only matches Bridge Return slots. The first return
    // switch is the one a player could reach while backtracking early.
    if let Some(slot) = return_slot {
        if names.get(BRIDGE_VOLUME) != Some(&BRIDGE_GATE) {
            return Err(invalid("missing Cortana Bridge Return trigger"));
        }
        let (thread, head) = n.typed_call(0, "begin", 4);
        let (wait, head) = call(n, head, 21, "sleep_until");
        let test = checkpoint::volume_test(n, (BRIDGE_GATE, BRIDGE_VOLUME as u16));
        n.link(head, test);
        literal(n, test, 7, 1);
        let (_, head) = call(n, wait, 508, "switch_bsp");
        literal(n, head, 7, u32::from(slot));
        definitions.push((RETURN_SCRIPT, 1, thread));
    }
    if let Some(plan) = &src.escape {
        if return_slot.is_none() {
            return Err(invalid("Cortana escape without return geometry"));
        }
        extraction::append(n, globals, definitions, mission, plan, names, blown)?;
    }
    Ok(armed)
}
