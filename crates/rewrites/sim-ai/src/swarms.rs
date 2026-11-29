//! Swarms (lane 1): `28d000` to `291000`.
//!
//! A swarm is a slot of `Ai::swarms`: a chain of objects (the swarm's own
//! bodies hold the links in their swarm block, see `foreign::swarm_block`),
//! and the actor that drives it.

use sim_world::Handle;

use crate::cx::AiCx;
use crate::entry::{Entry, Port};
use crate::foreign;
use crate::fp;
use crate::x;

const NONE: u32 = u32::MAX;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x28e160, "swarms::f28e160"),
    (0x28e200, "swarms::f28e200"),
    (0x28e390, "swarms::f28e390"),
    (0x28ff90, "swarms::f28ff90"),
    (0x290040, "swarms::f290040"),
];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[];

/// The swarm in the slot `raw` names.
fn swarm(cx: &AiCx, raw: u32) -> &crate::records::Swarm {
    match cx.ai.swarms.handle_at(raw as u16).and_then(|h| cx.ai.swarms.get(h)) {
        Some(s) => s,
        None => panic!("sim-ai: swarm slot {:#x} is free", raw & 0xffff),
    }
}

fn swarm_mut(cx: &mut AiCx, raw: u32) -> &mut crate::records::Swarm {
    let Some(h) = cx.ai.swarms.handle_at(raw as u16) else {
        panic!("sim-ai: swarm slot {:#x} is free", raw & 0xffff);
    };
    cx.ai.swarms.get_mut(h).expect("a handle just read is live")
}

/// The object after `object` in its swarm's chain: the word at `+0xc` of its swarm
/// block, none for an object without one.
pub fn next_object(cx: &AiCx, object: u32) -> u32 {
    let body = cx.obj(object);
    match foreign::swarm_block(body) {
        Some(block) => body.field(foreign::block_word(block, 0xc)),
        None => NONE,
    }
}

/// `28e160` (`eax` an actor): lets the actor's swarm go: the actor's link to it and its link
/// to the actor are cleared, and every object of the swarm has its block's `+4` cleared.
pub fn f28e160(cx: &mut AiCx, actor: Handle) {
    let sw = cx.actor(actor).other();
    if sw == NONE {
        return;
    }
    cx.actor_mut(actor).set_other(NONE);
    swarm_mut(cx, sw).set_actor(NONE);
    let mut object = swarm(cx, sw).object();
    while object != NONE {
        let next = next_object(cx, object);
        let body = cx.obj_mut(object);
        if let Some(block) = foreign::swarm_block(body) {
            body.set_field(foreign::block_word(block, 4), NONE);
        }
        object = next;
    }
}

/// `28e390` (stdcall: `swarm`, `object`, `release`, `finish`): takes `object` out of the swarm's chain.
/// `release` has `26ae30` and `b8540` let the object go; `finish` (the swarm now empty) has the swarm's
/// actor reset by `1e1a00` and the swarm freed. Whether the object was in the chain.
pub fn f28e390(cx: &mut AiCx, sw: Handle, object: u32, release: bool, finish: bool) -> bool {
    let swarm_raw = sw.raw();
    let first = swarm(cx, swarm_raw).object();
    if first == NONE {
        return false;
    }
    // `link` names the word that holds the handle being tested: the swarm's, then each block's `+0xc`.
    let mut link: Option<u32> = None;
    let mut current = first;
    let found_block = loop {
        let body = cx.obj(current);
        let Some(block) = foreign::swarm_block(body) else {
            return false;
        };
        if current == object {
            break block;
        }
        let next = body.field(foreign::block_word(block, 0xc));
        link = Some(current);
        if next == NONE {
            return false;
        }
        current = next;
    };
    let _ = found_block;
    // `*link = block.next`
    let after = {
        let body = cx.obj(object);
        let block = foreign::swarm_block(body).expect("a block just found");
        body.field(foreign::block_word(block, 0xc))
    };
    match link {
        None => swarm_mut(cx, swarm_raw).set_object(after),
        Some(prev) => {
            let body = cx.obj_mut(prev);
            let block = foreign::swarm_block(body).expect("a block just walked");
            body.set_field(foreign::block_word(block, 0xc), after);
        }
    }
    {
        let body = cx.obj_mut(object);
        let f = body.field(foreign::SWARM_FLAGS_12C);
        body.set_field(foreign::SWARM_FLAGS_12C, f & 0xfe);
    }
    if release {
        x::ai::f26ae30(cx, Handle::from_raw(object));
        x::obj::fb8540(cx, Handle::from_raw(object));
    }
    // Retail writes the block through the pointer it took before `b8540`; a body the release
    // freed is dead memory it writes harmlessly, so the write is skipped there.
    if cx.objects.handle_at(object as u16).is_some() {
        let body = cx.obj_mut(object);
        if let Some(block) = foreign::swarm_block(body) {
            for at in [8, 4, 0xc] {
                body.set_field(foreign::block_word(block, at), NONE);
            }
        }
    }
    let left = {
        let s = swarm_mut(cx, swarm_raw);
        let n = s.objects().wrapping_sub(1);
        s.set_objects(n);
        n
    };
    if left == 0 && finish {
        let actor = swarm(cx, swarm_raw).actor();
        if actor != NONE {
            crate::actors::f1e1a00(cx, Handle::from_raw(actor), 0);
        }
        f28e200(cx, sw);
    }
    true
}

/// `28e200` (`swarm` on the stack): frees the swarm: its objects are taken out one by one (released,
/// without finishing), its actor and spawner links cleared, the datum deleted.
pub fn f28e200(cx: &mut AiCx, sw: Handle) {
    let raw = sw.raw();
    if swarm(cx, raw).objects() > 0 {
        let mut object = swarm(cx, raw).object();
        while object != NONE {
            f28e390(cx, sw, object, true, false);
            object = swarm(cx, raw).object();
        }
    }
    let actor = swarm(cx, raw).actor();
    if actor != NONE && cx.actor(Handle::from_raw(actor)).other() == raw {
        cx.actor_mut(Handle::from_raw(actor)).set_other(NONE);
    }
    if swarm(cx, raw).spawned() != 0 {
        for spawner in cx.ai.swarm_spawners.iter_mut() {
            if spawner.swarm() == raw {
                spawner.set_swarm(NONE);
            }
        }
    }
    let Some(h) = cx.ai.swarms.handle_at(raw as u16) else {
        panic!("sim-ai: swarm slot {:#x} is free", raw & 0xffff);
    };
    cx.ai.swarms.free(h);
}

/// `28ff90` (`eax` an object): hands the object an idle control packet: the animation mode
/// `0x6000086`, flags `0x400000c`, the object's forward and up vectors; clears the hold bit.
pub fn f28ff90(cx: &mut AiCx, object: u32) {
    let mut packet = [0u32; 12];
    let mut forward = fp::FORWARD;
    let mut up = fp::UP;
    packet[0] = 0x0600_0086;
    packet[1] = 0x0400_000c;
    x::obj::fb9fc0(cx, Handle::from_raw(object), Some(&mut forward), Some(&mut up));
    for i in 0..3 {
        packet[6 + i] = forward[i].to_bits();
        packet[9 + i] = up[i].to_bits();
    }
    let body = cx.obj_mut(object);
    body.set_field(foreign::OBJECT_PACKET_13C, packet);
    let f = body.field(foreign::SWARM_FLAGS_12C);
    body.set_field(foreign::SWARM_FLAGS_12C, f & 0xfe);
}

/// `290040` (`eax` a swarm): gives every object of the swarm its idle control packet.
pub fn f290040(cx: &mut AiCx, sw: Handle) {
    let mut object = swarm(cx, sw.raw()).object();
    while object != NONE {
        let next = next_object(cx, object);
        f28ff90(cx, object);
        object = next;
    }
}
