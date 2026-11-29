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
    (0x28d930, "swarms::f28d930"),
    (0x28e160, "swarms::f28e160"),
    (0x28e200, "swarms::f28e200"),
    (0x28e390, "swarms::f28e390"),
    (0x28ff90, "swarms::f28ff90"),
    (0x290040, "swarms::f290040"),
    (0x28e600, "swarms::f28e600"),
    (0x28f3b0, "swarms::f28f3b0"),
    (0x28f600, "swarms::f28f600"),
    (0x28fd90, "swarms::f28fd90"),
    (0x28f700, "swarms::f28f700"),
    (0x28fc50, "swarms::f28fc50"),
    (0x28fdf0, "swarms::f28fdf0"),
];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[];

/// The swarm in the slot `raw` names.
fn swarm<'a>(cx: &'a AiCx<'_>, raw: u32) -> &'a crate::records::Swarm {
    match cx.ai.swarms.handle_at(raw as u16).and_then(|h| cx.ai.swarms.get(h)) {
        Some(s) => s,
        None => panic!("sim-ai: swarm slot {:#x} is free", raw & 0xffff),
    }
}

fn swarm_mut<'a>(cx: &'a mut AiCx<'_>, raw: u32) -> &'a mut crate::records::Swarm {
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

/// `28d930`: the swarm array and the five spawners are made; each spawner has no first handle and a zero count.
pub fn f28d930(cx: &mut AiCx) {
    cx.ai.swarms = sim_world::Pool::new(crate::store::SWARM_CAPACITY, crate::store::name::SWARM);
    for s in cx.ai.swarm_spawners.iter_mut() {
        s.set_count(0);
        s.set_first(NONE);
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

/// `28fd90` (`eax` a swarm, `esi` a prop reference): drops the prop reference wherever the swarm's
/// objects hold it, in their blocks' `+0x10` and `+0x50`.
pub fn f28fd90(cx: &mut AiCx, sw: u32, prop_ref: u32) {
    let mut object = swarm(cx, sw).object();
    while object != NONE {
        let body = cx.obj_mut(object);
        let Some(block) = foreign::swarm_block(body) else {
            return;
        };
        for at in [0x10, 0x50] {
            let word = foreign::block_word(block, at);
            if body.field(word) == prop_ref {
                body.set_field(word, NONE);
            }
        }
        object = body.field(foreign::block_word(block, 0xc));
    }
}

/// `28f600` (`eax` an object): hands the object the control packet its swarm block holds: the
/// block's flags, aim, up and move vectors, and its pending animation mode when it has one.
pub fn f28f600(cx: &mut AiCx, object: u32) {
    let (block, hold, v80, v8c, v98, pending, mode) = {
        let body = cx.obj(object);
        let Some(block) = foreign::swarm_block(body) else {
            return;
        };
        (
            block,
            body.field(foreign::block_at::<u8>(block, 0x57)),
            body.field(foreign::block_at::<[f32; 3]>(block, 0x80)),
            body.field(foreign::block_at::<[f32; 3]>(block, 0x8c)),
            body.field(foreign::block_at::<[f32; 3]>(block, 0x98)),
            body.field(foreign::block_at::<u8>(block, 0xa4)),
            [body.field(foreign::block_word(block, 0xac)), body.field(foreign::block_word(block, 0xa8))],
        )
    };
    let mut p = [0u32; 12];
    x::obj::f118f90(cx, &mut p);
    if hold != 0 {
        p[2] |= 0x10;
    } else {
        p[2] &= !0x10;
    }
    p[2] |= 8;
    for i in 0..3 {
        p[3 + i] = v98[i].to_bits();
        p[6 + i] = v80[i].to_bits();
        p[9 + i] = v8c[i].to_bits();
    }
    if pending != 0 {
        p[0] = mode[0];
        p[1] = mode[1];
        p[2] |= 1;
        cx.obj_mut(object).set_field(foreign::block_at::<u8>(block, 0xa4), 0);
    }
    cx.obj_mut(object).set_field(foreign::OBJECT_PACKET_13C, p);
}

/// `28e600` (`ecx` the swarm block, `object` on the stack): re-derives the block's aim and up
/// vectors from the object's own up vector `+0x1f0`: the aim is made square to it; when that
/// leaves no aim, the object's own forward and up are taken.
pub fn f28e600(cx: &mut AiCx, block: u32, object: u32) {
    {
        let body = cx.obj(object);
        if body.field(foreign::OBJECT_17C) != 1 || body.field(foreign::SWARM_FLAGS_12C) >> 5 & 1 != 0 {
            return;
        }
    }
    let up: [f32; 3] = cx.obj(object).field(foreign::OBJECT_VECTOR_1F0);
    let (w, v) = {
        let body = cx.obj_mut(object);
        body.set_field(foreign::block_at::<[f32; 3]>(block, 0x8c), up);
        (body.field(foreign::block_at::<[f32; 3]>(block, 0x80)), up)
    };
    let mut c = [
        w[2] * v[1] - v[2] * w[1],
        v[2] * w[0] - w[2] * v[0],
        v[0] * w[1] - v[1] * w[0],
    ];
    let mut fallback = true;
    if x::math::f30bf0(cx, &mut c) > 0.0 {
        let mut out = [
            v[2] * c[1] - v[1] * c[2],
            v[0] * c[2] - v[2] * c[0],
            v[1] * c[0] - v[0] * c[1],
        ];
        let len = x::math::f30bf0(cx, &mut out);
        cx.obj_mut(object).set_field(foreign::block_at::<[f32; 3]>(block, 0x80), out);
        // Retail falls back only when the new aim has no length at all.
        fallback = len == 0.0;
    }
    if fallback {
        let mut aim = cx.obj(object).field(foreign::block_at::<[f32; 3]>(block, 0x80));
        let mut upv = v;
        x::obj::fb9fc0(cx, Handle::from_raw(object), Some(&mut aim), Some(&mut upv));
        let body = cx.obj_mut(object);
        body.set_field(foreign::block_at::<[f32; 3]>(block, 0x80), aim);
        body.set_field(foreign::block_at::<[f32; 3]>(block, 0x8c), upv);
    }
}

/// `28f3b0` (stdcall: `actor`, `object`): steers the swarm object: the actor's character block
/// gives a wandering target (`295600`), whose small components are dropped; it becomes the object's
/// aim (when its block has no smoothing) or is added to the move vector, which is then held to
/// the cube of side 2.
pub fn f28f3b0(cx: &mut AiCx, actor: Handle, object: u32) {
    let block = {
        let body = cx.obj(object);
        match foreign::swarm_block(body) {
            Some(b) => b,
            None => return,
        }
    };
    let Some(elem) = crate::actors::f1e4b50(cx, actor) else {
        return;
    };
    let mut wander = {
        let bytes: [u8; crate::flocks::Wander::SIZE] = cx.obj(object).field(foreign::block_at(block, 0x64));
        crate::flocks::Wander::from_bytes(&bytes)
    };
    let mut out = crate::flocks::f295600(cx, &mut wander, 1.0, elem.f18, elem.f1c, true);
    cx.obj_mut(object).set_field(foreign::block_at(block, 0x64), wander.to_bytes());
    let limit = if cx.actor(actor).level2() > 1 { elem.f24 } else { elem.f20 };
    if limit > out[0].abs() {
        out[0] = 0.0;
    }
    if limit > out[1].abs() {
        out[1] = 0.0;
    }
    let smoothing = cx.obj(object).field(foreign::block_at::<i16>(block, 0x24));
    if smoothing == 0 {
        if x::math::f30bf0(cx, &mut out) > 0.0 {
            cx.obj_mut(object).set_field(foreign::block_at::<[f32; 3]>(block, 0x80), out);
            f28e600(cx, block, object);
            let body = cx.obj_mut(object);
            body.set_field(foreign::block_at::<[f32; 3]>(block, 0x98), [elem.f14, 0.0, 0.0]);
        }
    } else {
        let s = elem.f14;
        let body = cx.obj_mut(object);
        let mut m: [f32; 3] = body.field(foreign::block_at(block, 0x98));
        m[0] += s * out[0];
        m[1] += s * out[1];
        m[2] += out[2] * s;
        body.set_field(foreign::block_at::<[f32; 3]>(block, 0x98), m);
    }
    let body = cx.obj_mut(object);
    let mut m: [f32; 3] = body.field(foreign::block_at(block, 0x98));
    for c in m.iter_mut() {
        *c = if -1.0 > *c {
            -1.0
        } else if *c > 1.0 {
            1.0
        } else {
            *c
        };
    }
    body.set_field(foreign::block_at::<[f32; 3]>(block, 0x98), m);
}

/// `28e770` (`eax` an actor, `object` on the stack): the swarm object's state machine.
pub fn f28e770(cx: &mut AiCx, actor: Handle, object: u32) {
    let _ = (cx, actor, object);
    crate::gap!("swarms::f28e770: the swarm object's state machine", 0x28e770u32)
}

/// `28f700` (`actor` on the stack): the actor's swarm for the tick: its idle count is cleared once two
/// seconds have gone, each object has its state machine stepped (`28e770`) and steered (`28f3b0`), and
/// is handed its control packet (`28f600`).
pub fn f28f700(cx: &mut AiCx, actor: Handle) {
    let sw = cx.actor(actor).other();
    let since = swarm(cx, sw).since();
    let elapsed = cx.tick.tick.wrapping_sub(since) as i32 as f32 * cx.tick.dt;
    if elapsed > 2.0 {
        swarm_mut(cx, sw).set_o1c(0);
    }
    let mut object = swarm(cx, cx.actor(actor).other()).object();
    while object != NONE {
        let next = next_object(cx, object);
        f28e770(cx, actor, object);
        object = next;
    }
    let mut object = swarm(cx, cx.actor(actor).other()).object();
    while object != NONE {
        let next = next_object(cx, object);
        f28f3b0(cx, actor, object);
        object = next;
    }
    let mut object = swarm(cx, cx.actor(actor).other()).object();
    while object != NONE {
        let next = next_object(cx, object);
        f28f600(cx, object);
        object = next;
    }
}

/// `[0x4687a4]`: the pointer the image keeps to the zero vector, `0x440af4`.
const ZERO_VECTOR_PTR: u32 = 0x0044_0af4;

/// `28fc50` (`eax` a swarm's object, `edi` the object that hurt it, stdcall: `kind` a word): the
/// swarm is hurt: its block's actor is told (`1e2570`) the share each of its objects takes, one over
/// the swarm's count, and the swarm notes the tick and one more hit. Nothing happens for an object
/// with no block or no swarm.
pub fn f28fc50(cx: &mut AiCx, object: u32, source: u32, kind: i16) {
    let block = {
        let body = cx.obj(object);
        match foreign::swarm_block(body) {
            Some(b) => b,
            None => return,
        }
    };
    let (actor, swarm_raw) = {
        let body = cx.obj(object);
        (body.field(foreign::block_word(block, 4)), body.field(foreign::block_word(block, 8)))
    };
    if actor == NONE || swarm_raw == NONE {
        return;
    }
    // `1c9580`'s answer is the carrier; its flag is "not a flag-9 damage".
    let carrier = crate::notices::f1c9580(cx, source, kind != 9);
    let now = cx.tick.tick;
    let share = {
        let s = swarm_mut(cx, swarm_raw);
        s.set_o1c(s.o1c().wrapping_add(1));
        s.set_since(now);
        1.0f32 / f32::from(s.objects())
    };
    crate::actors::f1e2570(cx, Handle::from_raw(actor), kind, carrier, share, ZERO_VECTOR_PTR);
}

/// `28fdf0` (`eax` a swarm): every object of the swarm's chain that has a swarm block has the
/// dword at `+0x20` of the block set to none, ending at the first object that has no block.
pub fn f28fdf0(cx: &mut AiCx, swarm_raw: u32) {
    let mut object = swarm(cx, swarm_raw).object();
    while object != NONE {
        let block = match foreign::swarm_block(cx.obj(object)) {
            Some(b) => b,
            None => return,
        };
        let next = cx.obj(object).field(foreign::block_word(block, 0xc));
        cx.obj_mut(object).set_field(foreign::block_word(block, 0x20), NONE);
        object = next;
    }
}
