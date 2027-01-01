//! Independent return encounters. The mission advances on the dispatch
//! volumes, not the optional waves or the previous thread's last save.
use super::*;
use crate::scenario::{
    MACHINE_PLACEMENT,
    campaign::{ending, opening_threads::zero_shorts},
};
use escape::{BARRIER, COUNTERS, DOOR, DOOR_THREAD, Escape, INSIDE, PELICAN, ROUTE, SCREEN, WIN};
use overload::{device, object, position};

pub(super) fn bind(root: &Block) -> Result<()> {
    let names = table(root, OBJECT_NAMES, OBJECT_NAME_STRIDE as usize)?;
    // Both are scenery in the source, which the conversion writes as crates
    // only for push volumes. The generic object operations take either.
    for (name, index) in [SCREEN, BARRIER] {
        require_scenery_or_crate(root, index, name)?;
    }
    let rows = table(root, block(BlockKind::Machines).offset, MACHINE_PLACEMENT)?;
    for (name, index) in [DOOR, PELICAN] {
        require_object(root, index, name, object_type::MACHINE)?;
        let row = word(names, index * OBJECT_NAME_STRIDE as usize + 0x22);
        let Some(row) = rows.chunks_exact(MACHINE_PLACEMENT).nth(usize::from(row)) else {
            return Err(invalid("missing escape machine placement"));
        };
        if usize::from(word(row, placement::NAME)) != index
            || word(row, placement::FLAGS) & 0x41 != 0
        {
            return Err(invalid(format!(
                "unavailable Cortana escape machine {name}"
            )));
        }
    }
    Ok(())
}

fn door(n: &mut Syntax, slot: u32) -> usize {
    let (thread, head) = n.typed_call(0, "begin", 4);
    let (wait, head) = call(n, head, 21, "sleep_until");
    let (at, args) = n.typed_call(17, ">=", 5);
    let name = n.token(COUNTERS[1]);
    let counter = n.push(7, 7, 13, name, slot);
    n.link(head, at);
    n.link(args, counter);
    literal(n, counter, 7, 3);
    let ready = device(n, wait, DOOR, 254, 1.);
    let open = device(n, ready, DOOR, 256, 1.);
    let (wait, head) = call(n, open, 21, "sleep_until");
    let reached = position(n, head, DOOR);
    literal(n, reached, 7, 1);
    device(n, wait, DOOR, 254, 0.);
    thread
}

fn board(n: &mut Syntax, plan: &Escape, names: &[&str]) -> Result<usize> {
    let (thread, head) = n.typed_call(0, "begin", 4);
    let wait = checkpoint::volume_wait(n, head, names, INSIDE, &plan.board)?;
    let (clear, head) = call(n, wait, 752, "objectives_finish_up_to");
    literal(n, head, 8, 2);
    let [lead, pre, ticks, settle] = plan.fade;
    let lead = delay(n, clear, lead);
    let pre = delay(n, lead, pre);
    let erase = ending::black(n, pre, ticks, ticks, settle);
    // The film itself has no translated playback. Preserve the actual
    // post-film blackout and wait before the non-playtest end_mission.
    let black = ending::fade_out(n, erase, 0);
    let end = delay(n, black, plan.resume);
    ending::finish(n, end);
    Ok(thread)
}

pub(super) fn append(
    n: &mut Syntax,
    globals: &mut Block,
    definitions: &mut Vec<(&'static str, u16, usize)>,
    mut mission: usize,
    plan: &Escape,
    names: &[&str],
    blown: u32,
) -> Result<()> {
    let first = definitions.len() as u32 + 1;
    let counter = (globals.bytes.len() / 0x28) as u32;
    zero_shorts(n, globals, &COUNTERS)?;
    for (i, name) in ROUTE.into_iter().enumerate() {
        let enter = &plan.dispatch[i];
        let trigger = format!("tv_{name}");
        if names.get(enter.volume).copied() != Some(trigger.as_str()) {
            return Err(invalid("Cortana escape volume mismatch"));
        }
        let wait = if i == 0 {
            checkpoint::volume_wait(n, mission, names, &trigger, enter)?
        } else {
            let (sleep, head) = call(n, mission, 21, "sleep_until");
            let (and, args) = n.typed_call(5, "and", 5);
            let token = n.token(reactor::BLOWN);
            let flag = n.push(5, 5, 13, token, blown);
            let volume = checkpoint::volume_test(n, (&trigger, enter.volume as u16));
            n.link(head, and);
            n.link(args, flag);
            n.link(flag, volume);
            literal(n, and, 7, enter.interval as u32);
            sleep
        };
        mission = fade::wake(n, wait, name, first + i as u32);
        let (thread, head) = n.typed_call(0, "begin", 4);
        let mut tail = if i == 0 {
            delay(n, head, 1)
        } else {
            save(n, head)
        };
        if i == 1 {
            let armed = fade::wake(n, tail, DOOR_THREAD, first + 4);
            let (remove, head) = call(n, armed, 52, "object_destroy");
            object(n, head, SCREEN, 56, 50);
            let (create, head) = call(n, remove, 48, "object_create_anew");
            object(n, head, BARRIER, 56, 56);
            tail = create;
        }
        if i < 2 {
            checkpoint::objectives(
                n,
                tail,
                &plan.gates[i],
                COUNTERS[i],
                counter + i as u32,
                names,
                None,
            )?;
        } else if i == 3 {
            fade::wake(n, tail, WIN, first + 5);
        }
        definitions.push((name, 1, thread));
    }
    definitions.push((DOOR_THREAD, 1, door(n, counter + 1)));
    definitions.push((WIN, 1, board(n, plan, names)?));
    Ok(())
}
