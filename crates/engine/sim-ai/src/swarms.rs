//! Swarms (lane 1): `28d000` to `291000`.
//!
//! A swarm is a slot of `Ai::swarms`: a chain of objects (the swarm's own
//! bodies hold the links in their swarm block, see `foreign::swarm_block`),
//! and the actor that drives it.

use sim_world::Handle;

use crate::cx::AiCx;
use crate::entry::{Args, Entry, Port, Reg, Ret, RetKind, Sig};
use crate::foreign;
use crate::fp;
use crate::x;

const NONE: u32 = u32::MAX;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x28d930, "swarms::swarms_initialize"),
    (0x28e160, "swarms::actor_detach_swarm"),
    (0x28e200, "swarms::swarm_delete"),
    (0x28e390, "swarms::swarm_remove_creature"),
    (0x28ff90, "swarms::swarm_freeze_creature"),
    (0x290040, "swarms::swarm_freeze"),
    (0x28e600, "swarms::creature_generate_up_vector"),
    (0x28e770, "swarms::swarm_creature_update"),
    (0x28f3b0, "swarms::swarm_movement_update"),
    (0x28f600, "swarms::swarm_creature_control"),
    (0x28fd90, "swarms::swarm_flush_prop"),
    (0x28f700, "swarms::swarm_update"),
    (0x28fc50, "swarms::swarm_handle_creature_death"),
    (0x28fdf0, "swarms::swarm_flush_structure_indices"),
    (0x28fb50, "swarms::swarm_perception_creature_from_swarm"),
    (0x290250, "swarms::swarm_spawner_new"),
    (0x290b90, "swarms::swarm_spawners_handle_deleted_object"),
];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[
    Entry::new(0x28fc50, Sig::new(&[Reg::Eax, Reg::Edi], 1, RetKind::None), thunk_swarm_handle_creature_death).replaces_guest(),
    Entry::new(0x28fdf0, Sig::new(&[Reg::Eax], 0, RetKind::None), thunk_swarm_flush_structure_indices).replaces_guest(),
    Entry::new(0x290250, Sig::new(&[], 7, RetKind::Eax), thunk_swarm_spawner_new).replaces_guest().reads_no_tags(),
    Entry::new(0x290b90, Sig::new(&[], 1, RetKind::None), thunk_swarm_spawners_handle_deleted_object).replaces_guest().reads_no_tags(),
];

type Fut<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>>;

/// `28fc50`.
fn thunk_swarm_handle_creature_death<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        swarm_handle_creature_death(cx, args.eax(), args.edi(), args.stack(0) as u16 as i16).await;
        Ret::none()
    })
}

/// `28fdf0`.
fn thunk_swarm_flush_structure_indices<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        swarm_flush_structure_indices(cx, args.eax());
        Ret::none()
    })
}

/// `290250`.
fn thunk_swarm_spawner_new<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        let words = std::array::from_fn(|i| args.stack(i));
        Ret::eax(swarm_spawner_new(cx, words).await)
    })
}

/// `290b90`.
fn thunk_swarm_spawners_handle_deleted_object<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        swarm_spawners_handle_deleted_object(cx, args.stack(0));
        Ret::none()
    })
}

/// The swarm in the slot `raw` names: a free slot is a gap at the caller and the guest's stale
/// element ([`crate::slots`]).
#[track_caller]
fn swarm<'a>(cx: &'a AiCx<'_>, raw: u32) -> &'a crate::records::Swarm {
    crate::slot!(cx.ai, swarms, raw)
}

#[track_caller]
pub(crate) fn swarm_mut<'a>(cx: &'a mut AiCx<'_>, raw: u32) -> &'a mut crate::records::Swarm {
    crate::slot_mut!(cx.ai, swarms, raw)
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

/// `28d930`: the swarm array (`limits.swarms` slots) and the spawners (`limits.swarm_spawners`, retail
/// five) are made; each spawner has no first handle and a zero count.
pub fn swarms_initialize(cx: &mut AiCx) {
    let limits = cx.ai.limits;
    cx.ai.swarms = sim_world::Pool::new(limits.swarms, crate::store::name::SWARM);
    cx.ai.swarm_spawners.resize_with(limits.swarm_spawners as usize, Default::default);
    for s in cx.ai.swarm_spawners.iter_mut() {
        s.set_count(0);
        s.set_first(NONE);
    }
}

/// `28e160` (`eax` an actor): lets the actor's swarm go: the actor's link to it and its link
/// to the actor are cleared, and every object of the swarm has its block's `+4` cleared.
pub fn actor_detach_swarm(cx: &mut AiCx, actor: Handle) {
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
pub async fn swarm_remove_creature(cx: &mut AiCx<'_>, sw: Handle, object: u32, release: bool, finish: bool) -> bool {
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
        x::ai::clump_handle_deleted_object(cx, Handle::from_raw(object)).await;
        x::obj::object_delete(cx, Handle::from_raw(object)).await;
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
            crate::actors::actor_delete(cx, Handle::from_raw(actor), 0).await;
        }
        Box::pin(swarm_delete(cx, sw)).await;
    }
    true
}

/// `28e200` (`swarm` on the stack): frees the swarm: its objects are taken out one by one (released,
/// without finishing), its actor and spawner links cleared, the datum deleted.
pub async fn swarm_delete(cx: &mut AiCx<'_>, sw: Handle) {
    let raw = sw.raw();
    if swarm(cx, raw).objects() > 0 {
        let mut object = swarm(cx, raw).object();
        while object != NONE {
            Box::pin(swarm_remove_creature(cx, sw, object, true, false)).await;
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
    crate::slots::delete(&mut cx.ai.swarms, "swarm", raw);
}

/// `28ff90` (`eax` an object): hands the object an idle control packet: the animation mode
/// `0x6000086`, flags `0x400000c`, the object's forward and up vectors; clears the hold bit.
pub async fn swarm_freeze_creature(cx: &mut AiCx<'_>, object: u32) {
    let mut packet = [0u32; 12];
    let mut forward = fp::FORWARD;
    let mut up = fp::UP;
    packet[0] = 0x0600_0086;
    packet[1] = 0x0400_000c;
    x::obj::object_get_orientation(cx, Handle::from_raw(object), Some(&mut forward), Some(&mut up)).await;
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
pub async fn swarm_freeze(cx: &mut AiCx<'_>, sw: Handle) {
    let mut object = swarm(cx, sw.raw()).object();
    while object != NONE {
        let next = next_object(cx, object);
        swarm_freeze_creature(cx, object).await;
        object = next;
    }
}

/// `290250` (stack 0 to 6 seven words, `ret 0x1c`): the swarm table's entry, which `1ca290` forwards a
/// character effect to (the character, the ticks, the effect's object, the node, the part's two words and
/// the location). The first spawner whose count (`+0x4c`, signed) is not above 0 spawns: `2902b0` with the
/// seven words and the spawner's index as its eighth, and `eax` is what it answers. With every spawner busy
/// `eax` is the spawner count. Retail walks five (`290272`: `cmp ax, 5`, and answers 5 when none is free);
/// the walk is the spawner block's length, `Limits::swarm_spawners`. `2902b0` takes the index only and
/// addresses the block by it, so it holds no count.
pub async fn swarm_spawner_new(cx: &mut AiCx<'_>, words: [u32; 7]) -> u32 {
    let Some(index) = cx.ai.swarm_spawners.iter().position(|s| s.count() as i16 <= 0) else {
        return cx.ai.swarm_spawners.len() as u32;
    };
    let mut stack = [0u32; 8];
    stack[..7].copy_from_slice(&words);
    stack[7] = index as u32;
    x::ai::swarm_spawner_new_at_index(cx, stack).await
}

/// `290b90` (stack 0 an object, `ret 4`): every spawner whose first handle (`+0`) is the object lets go:
/// the swarm it made (`+0x48`) has its spawned byte (`+0x31`) cleared, and the first handle, the swarm and
/// the count (`+0x4c`) are reset to none, none and 0. Retail walks five (`290ba2`: `mov edi, 5`); the walk
/// is the spawner block's length, `Limits::swarm_spawners`. Retail writes the byte by the swarm's index
/// without its salt; a free slot's bytes are cleared when the slot is taken (`16b840`), so a free slot is
/// left alone here.
pub fn swarm_spawners_handle_deleted_object(cx: &mut AiCx, object: u32) {
    let ai = &mut *cx.ai;
    for spawner in ai.swarm_spawners.iter_mut() {
        if spawner.first() != object {
            continue;
        }
        let made = spawner.swarm();
        if made != NONE
            && let Some(h) = ai.swarms.handle_at(made as u16)
            && let Some(s) = ai.swarms.get_mut(h)
        {
            s.set_spawned(0);
        }
        spawner.set_first(NONE);
        spawner.set_swarm(NONE);
        spawner.set_count(0);
    }
}

/// `28fd90` (`eax` a swarm, `esi` a prop reference): drops the prop reference wherever the swarm's
/// objects hold it, in their blocks' `+0x10` and `+0x50`.
pub fn swarm_flush_prop(cx: &mut AiCx, sw: u32, prop_ref: u32) {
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
pub async fn swarm_creature_control(cx: &mut AiCx<'_>, object: u32) {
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
    x::obj::creature_control_clear(cx, &mut p).await;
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
pub async fn creature_generate_up_vector(cx: &mut AiCx<'_>, block: u32, object: u32) {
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
        x::obj::object_get_orientation(cx, Handle::from_raw(object), Some(&mut aim), Some(&mut upv)).await;
        let body = cx.obj_mut(object);
        body.set_field(foreign::block_at::<[f32; 3]>(block, 0x80), aim);
        body.set_field(foreign::block_at::<[f32; 3]>(block, 0x8c), upv);
    }
}

/// `28f3b0` (stdcall: `actor`, `object`): steers the swarm object: the actor's character block
/// gives a wandering target (`295600`), whose small components are dropped; it becomes the object's
/// aim (when its block has no smoothing) or is added to the move vector, which is then held to
/// the cube of side 2.
pub async fn swarm_movement_update(cx: &mut AiCx<'_>, actor: Handle, object: u32) {
    let block = {
        let body = cx.obj(object);
        match foreign::swarm_block(body) {
            Some(b) => b,
            None => return,
        }
    };
    let Some(elem) = crate::actors::character_definition_swarm_multi_properties_get(cx, actor) else {
        return;
    };
    let mut wander = {
        let bytes: [u8; crate::flocks::Wander::SIZE] = cx.obj(object).field(foreign::block_at(block, 0x64));
        crate::flocks::Wander::from_bytes(&bytes)
    };
    let mut out = crate::flocks::perlin_state_update(cx, &mut wander, 1.0, elem.f18, elem.f1c, true);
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
            creature_generate_up_vector(cx, block, object).await;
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

/// A field of the object's swarm block `block`, `at` bytes in.
fn bget<T: guest_layout::Field>(cx: &AiCx, object: u32, block: u32, at: u32) -> T {
    cx.obj(object).field(foreign::block_at::<T>(block, at))
}

fn bset<T: guest_layout::Field>(cx: &mut AiCx, object: u32, block: u32, at: u32, v: T) {
    cx.obj_mut(object).set_field(foreign::block_at::<T>(block, at), v);
}

fn swarm_vec(cx: &AiCx, sw: u32, at: usize) -> [f32; 3] {
    let b = &swarm(cx, sw).bytes;
    std::array::from_fn(|i| f32::from_bits(u32::from_le_bytes([b[at + 4 * i], b[at + 4 * i + 1], b[at + 4 * i + 2], b[at + 4 * i + 3]])))
}

fn swarm_set_vec(cx: &mut AiCx, sw: u32, at: usize, v: [f32; 3]) {
    let b = &mut swarm_mut(cx, sw).bytes;
    for (i, f) in v.iter().enumerate() {
        b[at + 4 * i..at + 4 * i + 4].copy_from_slice(&f.to_bits().to_le_bytes());
    }
}

fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `28e5c0` (`eax` an object, `ecx` its swarm block): the block's pause ticks (`+0x4c`) count down by
/// one while it is not holding (`+0x57`) and the object is a swarm member.
fn swarm_creature_update_timers(cx: &mut AiCx, object: u32, block: u32) {
    if bget::<u8>(cx, object, block, 0x57) != 0 || cx.obj(object).field(foreign::SWARM_FLAGS_12C) >> 5 & 1 != 0 {
        return;
    }
    let w: i16 = bget(cx, object, block, 0x4c);
    if w > 0 {
        bset(cx, object, block, 0x4c, w - 1);
    }
}

/// `28eb1f` (modes 1 and 2 once their pause is over, and 3): the object steers at the target `p`, its
/// pace and turn rates held down by what the character block allows.
fn follow(cx: &mut AiCx, object: u32, block: u32, cb: &crate::tags::CharBlock68, found: bool, p: [f32; 3]) {
    if !found {
        return;
    }
    let mut e = sub3(p, bget(cx, object, block, 0x14));
    let len = x::math::f30bf0(cx, &mut e);
    if !(len > 0.0) {
        return;
    }
    bset(cx, object, block, 0x80, e);
    if len > cb.f10 {
        bset(cx, object, block, 0x98, fp::FORWARD);
        if 0.0 > bget::<f32>(cx, object, block, 0x68) {
            bset(cx, object, block, 0x68, 0.0f32);
        }
        if 0.0 > bget::<f32>(cx, object, block, 0x74) {
            bset(cx, object, block, 0x74, 0.0f32);
        }
    } else if cb.f0c > len {
        bset(cx, object, block, 0x98, [-1.0f32, 0.0, 0.0]);
        if bget::<f32>(cx, object, block, 0x68) > 0.0 {
            bset(cx, object, block, 0x68, 0.0f32);
        }
        if bget::<f32>(cx, object, block, 0x74) > 0.0 {
            bset(cx, object, block, 0x74, 0.0f32);
        }
    }
}

/// `28e770` (`eax` an actor, `object` on the stack): the swarm object's state machine. The block's
/// mode (`+0x24`) is the actor's mode (`+0x4a4`), the object's own (4: it has a parent) or the target's
/// (5); each tick the block gets its move vector (`+0x80`), up vector (`+0x98`), pace and hold from the
/// mode, then `28e600` squares the aim. The modes are the eight of the jump table at `0x28f0c0`.
pub async fn swarm_creature_update(cx: &mut AiCx<'_>, actor: Handle, object: u32) {
    let cb = crate::actors::character_definition_swarm_multi_properties_get(cx, actor);
    let Some(block) = foreign::swarm_block(cx.obj(object)) else {
        return;
    };
    let Some(cb) = cb else {
        return;
    };
    let sw = cx.actor(actor).other();
    swarm_creature_update_timers(cx, object, block);

    let (mode, kind, target): (i16, i16, u32) = {
        let a = cx.actor(actor);
        let m = i16::from(a.bytes[0x4a4] as i8);
        let k = i16::from(a.bytes[0x4a5] as i8);
        let t = u32::from_le_bytes([a.bytes[0x4a8], a.bytes[0x4a9], a.bytes[0x4aa], a.bytes[0x4ab]]);
        if bget::<u8>(cx, object, block, 0) & 1 != 0 {
            (4, 1, cx.obj(object).field(foreign::OBJECT_14))
        } else {
            let w: u32 = bget(cx, object, block, 0x50);
            if w != NONE { (5, 2, w) } else { (m, k, t) }
        }
    };
    let (found, handle, p, q) = x::ai::swarm_target_get_info(cx, target, kind).await;

    let v70: [f32; 3] = cx.obj(object).field(foreign::OBJECT_70);
    let v7c: [f32; 3] = cx.obj(object).field(foreign::OBJECT_7C);
    bset(cx, object, block, 0x80, v70);
    bset(cx, object, block, 0x8c, v7c);
    bset(cx, object, block, 0x98, fp::ZERO);
    if mode != bget::<i16>(cx, object, block, 0x24) {
        bset(cx, object, block, 0x26, 0i16);
    } else {
        let n: i16 = bget(cx, object, block, 0x26);
        bset(cx, object, block, 0x26, n.wrapping_add(1));
    }
    let timed = f32::from(bget::<i16>(cx, object, block, 0x26)) * cx.tick.dt;

    match mode {
        0 => {
            if swarm(cx, sw).bytes[0x30] == 0 {
                let home = swarm_vec(cx, sw, 8);
                swarm_set_vec(cx, sw, 0x24, home);
                swarm_mut(cx, sw).bytes[0x30] = 1;
            }
            let at: [f32; 3] = bget(cx, object, block, 0x14);
            let d = sub3(swarm_vec(cx, sw, 0x24), at);
            let held: u8 = bget(cx, object, block, 0x56);
            let sum = (d[2] * d[2] + d[1] * d[1]) + d[0] * d[0];
            if held == 0 && !(sum > 9.0) {
                // Close enough that it was not moving: nothing.
            } else if 1.0 > sum {
                bset(cx, object, block, 0x56, 0u8);
            } else {
                let mut d = sub3(swarm_vec(cx, sw, 0x24), at);
                if x::math::f30bf0(cx, &mut d) > 0.0 {
                    bset(cx, object, block, 0x80, d);
                    bset(cx, object, block, 0x98, fp::FORWARD);
                }
                bset(cx, object, block, 0x56, 1u8);
            }
        }
        1 | 2 => 'm: {
            if !found {
                break 'm;
            }
            let at: [f32; 3] = bget(cx, object, block, 0x14);
            let mut e = sub3(p, at);
            if !(x::math::f30bf0(cx, &mut e) > 0.0) {
                break 'm;
            }
            if bget::<u8>(cx, object, block, 0x57) != 0 || cx.obj(object).field(foreign::SWARM_FLAGS_12C) >> 5 & 1 != 0 {
                break 'm;
            }
            if bget::<i16>(cx, object, block, 0x4c) > 0 {
                follow(cx, object, block, &cb, found, p);
                break 'm;
            }
            bset(cx, object, block, 0x80, e);
            bset(cx, object, block, 0x98, fp::FORWARD);
            let v: [f32; 3] = cx.obj(object).field(foreign::OBJECT_70);
            let dot = (e[2] * v[2] + e[1] * v[1]) + v[0] * e[0];
            if !(dot > 0.95) {
                break 'm;
            }
            let mut out: [f32; 3] = bget(cx, object, block, 0x58);
            let reached = x::ai::swarm_creature_moving_jump(cx, object, q, &mut out, 0.9, 2.7).await;
            bset(cx, object, block, 0x58, out);
            if !reached {
                break 'm;
            }
            let x87 = fp::x87();
            let pause = fp::rand_range(&x87, &mut *cx.rng, 1.0, 3.0);
            let pause = f32::from_bits(x87.store32(pause));
            bset(cx, object, block, 0x57, 1u8);
            let ticks = x::game::game_seconds_to_ticks_round(cx, pause);
            bset(cx, object, block, 0x4c, ticks as i16);
        }
        3 => follow(cx, object, block, &cb, found, p),
        4 => 'm: {
            if cx.obj(object).field(foreign::SWARM_FLAGS_12C) >> 1 & 1 != 0 {
                break 'm;
            }
            if !(timed > 1.0) {
                break 'm;
            }
            x::obj::object_detach(cx, object).await;
            if !found {
                break 'm;
            }
            let here = x::obj::object_get_origin(cx, object).await;
            let mut e = [here[0] - p[0], here[1] - p[1], 0.0];
            if !(x::math::f30bf0(cx, &mut e) > 0.0) {
                break 'm;
            }
            let next = [e[0] + here[0], here[1] + e[1], here[2] + e[2]];
            let mut out: [f32; 3] = bget(cx, object, block, 0x58);
            let reached = x::ai::swarm_creature_moving_jump(cx, object, next, &mut out, 0.9, 2.7).await;
            bset(cx, object, block, 0x58, out);
            if reached {
                bset(cx, object, block, 0x57, 1u8);
            }
        }
        5 => 'm: {
            if !found {
                break 'm;
            }
            let (marker, count) = match bget::<i16>(cx, object, block, 0x54) {
                0 => x::obj::internal_object_get_markers_by_string_id(cx, handle, 0x0f00_05b4).await,
                1 => x::obj::internal_object_get_markers_by_string_id(cx, handle, 0x0e00_05b5).await,
                _ => {
                    bset(cx, object, block, 0x50, NONE);
                    break 'm;
                }
            };
            if count <= 0 {
                bset(cx, object, block, 0x50, NONE);
                break 'm;
            }
            let here = x::obj::object_get_origin(cx, object).await;
            let m = [f32::from_bits(marker[24]), f32::from_bits(marker[25]), f32::from_bits(marker[26])];
            let mut d = sub3(m, here);
            let len = x::math::f30bf0(cx, &mut d);
            if !(len > 0.0) {
                break 'm;
            }
            bset(cx, object, block, 0x80, d);
            bset(cx, object, block, 0x98, fp::FORWARD);
            if 0.2 > len {
                x::ai::swarm_creature_infect(cx, d, &marker, object, handle).await;
                break 'm;
            }
            let (flag, up): (u8, [f32; 3]) = {
                let body = cx.obj(object);
                (body.field(foreign::OBJECT_17C), body.field(foreign::OBJECT_VECTOR_1F0))
            };
            if flag != 1 || cx.obj(object).field(foreign::SWARM_FLAGS_12C) >> 5 & 1 != 0 {
                break 'm;
            }
            let dot = (up[1] * d[1] + up[0] * d[0]) + d[2] * up[2];
            if -0.99 > dot || (up[2] > 0.707_106_77 && dot > 0.99) {
                bset(cx, object, block, 0x50, NONE);
            }
        }
        6 => 'm: {
            if !found {
                break 'm;
            }
            let at: [f32; 3] = bget(cx, object, block, 0x14);
            let mut e = sub3(at, p);
            let len = x::math::f30bf0(cx, &mut e);
            if !(len > 0.0) {
                break 'm;
            }
            if cb.f04 > len {
                bset(cx, object, block, 0x80, e);
                bset(cx, object, block, 0x98, fp::FORWARD);
                let mut f = sub3(at, swarm_vec(cx, sw, 8));
                if !(x::math::f30bf0(cx, &mut f) > 0.0) {
                    break 'm;
                }
                let mut t = timed;
                if 0.0 > t {
                    t = 0.0;
                } else if t > 5.0 {
                    t = 5.0;
                }
                let scale = (1.0 - t * 0.333_333_34) * 2.0;
                let v: [f32; 3] = bget(cx, object, block, 0x80);
                let mut v = [v[0] + scale * f[0], v[1] + f[1] * scale, v[2] + f[2] * scale];
                if x::math::f30bf0(cx, &mut v) == 0.0 {
                    bset(cx, object, block, 0x80, e);
                } else {
                    bset(cx, object, block, 0x80, v);
                }
            } else {
                bset(cx, object, block, 0x80, [-e[0], -e[1], -e[2]]);
                bset(cx, object, block, 0x98, fp::ZERO);
            }
        }
        7 => {
            let mut aim: [f32; 3] = bget(cx, object, block, 0x80);
            let mut up: [f32; 3] = bget(cx, object, block, 0x98);
            x::ai::swarm_action_execute_command_script(cx, object, &mut aim, &mut up).await;
            bset(cx, object, block, 0x80, aim);
            bset(cx, object, block, 0x98, up);
        }
        _ => {}
    }
    bset(cx, object, block, 0x24, mode);
    if mode != 0 {
        swarm_mut(cx, sw).bytes[0x30] = 0;
    }
    creature_generate_up_vector(cx, block, object).await;
}

/// `28f700` (`actor` on the stack): the actor's swarm for the tick: its idle count is cleared once two
/// seconds have gone, each object has its state machine stepped (`28e770`) and steered (`28f3b0`), and
/// is handed its control packet (`28f600`).
pub async fn swarm_update(cx: &mut AiCx<'_>, actor: Handle) {
    let sw = cx.actor(actor).other();
    let since = swarm(cx, sw).since();
    let elapsed = cx.tick.tick.wrapping_sub(since) as i32 as f32 * cx.tick.dt;
    if elapsed > 2.0 {
        swarm_mut(cx, sw).set_o1c(0);
    }
    let mut object = swarm(cx, cx.actor(actor).other()).object();
    while object != NONE {
        let next = next_object(cx, object);
        swarm_creature_update(cx, actor, object).await;
        object = next;
    }
    let mut object = swarm(cx, cx.actor(actor).other()).object();
    while object != NONE {
        let next = next_object(cx, object);
        swarm_movement_update(cx, actor, object).await;
        object = next;
    }
    let mut object = swarm(cx, cx.actor(actor).other()).object();
    while object != NONE {
        let next = next_object(cx, object);
        swarm_creature_control(cx, object).await;
        object = next;
    }
}

/// `[0x4687a4]`: the pointer the image keeps to the zero vector, `0x440af4`.
const ZERO_VECTOR_PTR: u32 = 0x0044_0af4;

/// `28fc50` (`eax` a swarm's object, `edi` the object that hurt it, stdcall: `kind` a word): the
/// swarm is hurt: its block's actor is told (`1e2570`) the share each of its objects takes, one over
/// the swarm's count, and the swarm notes the tick and one more hit. Nothing happens for an object
/// with no block or no swarm.
pub async fn swarm_handle_creature_death(cx: &mut AiCx<'_>, object: u32, source: u32, kind: i16) {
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
    let carrier = crate::notices::ai_get_unit_responsible_for_damage(cx, source, kind != 9).await;
    let now = cx.tick.tick;
    let share = {
        let s = swarm_mut(cx, swarm_raw);
        s.set_o1c(s.o1c().wrapping_add(1));
        s.set_since(now);
        1.0f32 / f32::from(s.objects())
    };
    crate::actors::actor_handle_damage(cx, Handle::from_raw(actor), kind, carrier, share, ZERO_VECTOR_PTR).await;
}

/// `28fdf0` (`eax` a swarm): every object of the swarm's chain that has a swarm block has the
/// dword at `+0x20` of the block set to none, ending at the first object that has no block.
pub fn swarm_flush_structure_indices(cx: &mut AiCx, swarm_raw: u32) {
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

/// `28fb50` (`ecx` a swarm, stack 0 a pointer to a record whose three floats at `+0xc` are a point,
/// stack 1 an object): the swarm's object nearest the point, none (all ones) when it has none. The
/// squared distance (`z`, then `x`, then `y` added up) is scaled by 2.25 for an object whose swarm
/// block has flag bit 0 and by 0.36 for the given object when it does not; the first object with the
/// least scaled distance wins (a later one only when strictly below). An object without a block
/// stops by name: retail reads the flag byte at address 0.
pub fn swarm_perception_creature_from_swarm(cx: &mut AiCx, swarm_raw: u32, point_at: u32, preferred: u32) -> u32 {
    let point = [0xc, 0x10, 0x14].map(|o| f32::from_bits(cx.mem_u32(point_at.wrapping_add(o))));
    nearest(cx, swarm_raw, point, preferred)
}

/// `28fb50` over a point the caller holds (the three floats it would read at `+0xc` of its record).
pub fn nearest(cx: &mut AiCx, swarm_raw: u32, point: [f32; 3], preferred: u32) -> u32 {
    let mut best = f32::from_bits(0x7f7f_ffff);
    let mut found = NONE;
    let mut object = swarm(cx, swarm_raw).object();
    while object != NONE {
        let body = cx.obj(object);
        let (next, at, flags) = match foreign::swarm_block(body) {
            Some(block) => (
                body.field(foreign::block_word(block, 0xc)),
                [0x14, 0x18, 0x1c].map(|o| body.field(foreign::block_at::<f32>(block, o))),
                body.field(foreign::block_at::<u8>(block, 0)),
            ),
            None => {
                // `28fbc7`: no block ends the chain (`or esi, -1`) and leaves the block pointer null
                // (`28fbd9`), so the point and the flag byte read through it are zero.
                crate::gap!((), "28fb50: a swarm object with no block reads it through a null", 0x28fbd9u32);
                (NONE, [0.0; 3], 0u8)
            }
        };
        let (dx, dy, dz) = (point[0] - at[0], point[1] - at[1], point[2] - at[2]);
        let mut d = (dz * dz + dx * dx) + dy * dy;
        if flags & 1 != 0 {
            d *= f32::from_bits(0x4010_0000);
        } else if object == preferred {
            d *= f32::from_bits(0x3eb8_51ec);
        }
        if best > d {
            best = d;
            found = object;
        }
        object = next;
    }
    found
}
