//! Clumps, membership (lane 17): `269de0` to `26b630`. What a clump holds: the props it takes for
//! the objects near it, the prop references its actors make to them, and the clump's own state.
//!
//! A pointer to a clump, a prop or a prop reference in retail is its handle here (the slot's low
//! word indexes the array, as retail does with no salt compare). The block `269e60` writes for its
//! caller, the count word and the array of `269de0` are the caller's Rust blocks ([`Candidate`]).

use sim_objects::marks::{self, Marks};
use sim_world::Handle;

use crate::cx::AiCx;
use crate::entry::{Entry, Port};
use crate::fp;
use crate::l2::{self, NONE, rd16, rd32, wr8, wr16, wr32};
use crate::records::{Prop, PropRef};
use crate::x::{self, ai::{CANDIDATES, Candidate}};

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x269de0, "clumps::membership::recursive_clump_consider_object"),
    (0x269e60, "clumps::membership::clump_consider_object"),
    (0x26a210, "clumps::membership::clump_refresh_props"),
    (0x26a310, "clumps::membership::clump_new_prop_init"),
    (0x26a480, "clumps::membership::clump_cull_props"),
    (0x26a4f0, "clumps::membership::clump_new_prop_internal"),
    (0x26a740, "clumps::membership::clump_new_prop"),
    (0x26a780, "clumps::membership::f26a780"),
    (0x26a7d0, "clumps::membership::clump_new_prop_absorb"),
    (0x26a860, "clumps::membership::f26a860"),
    (0x26a8d0, "clumps::membership::clump_new_prop_ref"),
    (0x26a960, "clumps::membership::clump_add_prop"),
    (0x26aa40, "clumps::membership::actor_add_prop_ref"),
    (0x26aaf0, "clumps::membership::clump_delete_prop"),
    (0x26abd0, "clumps::membership::actor_remove_prop_ref"),
    (0x26ac60, "clumps::membership::clump_remove_prop_ref"),
    (0x26ace0, "clumps::membership::clump_create_new_prop_ref"),
    (0x26add0, "clumps::membership::clump_prop_acknowledged_by_someone"),
    (0x26ae30, "clumps::membership::clump_handle_deleted_object"),
    (0x26b120, "clumps::membership::clump_get_prop_datum"),
    (0x26b1d0, "clumps::membership::actor_remove_unacknowledged_prop_refs"),
    (0x26b290, "clumps::membership::clump_update_behavior_state"),
];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[];

/// `[0x4de2fc]`: the visit generation; the installed object marks (`sim_objects::marks`, retail's `0x4de300`)
/// hold a word an object slot, the generation that last visited it.
const VISIT_GENERATION: u32 = Marks::RETAIL.generation;
/// `[0x4de2f8]`: a byte `26a740` holds set while it walks.
const VISIT_ACTIVE: u32 = Marks::RETAIL.active;

/// `cvttss2si`: the all-ones-high "integer indefinite" for a NaN or a value out of range.
fn cvtt(v: f32) -> i32 {
    if v.is_nan() || v >= 2_147_483_648.0 || v < -2_147_483_648.0 { i32::MIN } else { v as i32 }
}

/// `[0x45dbd8]` is 0.0 and `[0x45dbc0]` is 1.0: `comiss; jbe` each way, so a NaN passes through.
fn clamp01(v: f32) -> f32 {
    if 0.0 > v {
        0.0
    } else if v > 1.0 {
        1.0
    } else {
        v
    }
}

/// `bec70`: marks the object visited in this generation; false when it already was, or when its slot is past
/// the marks (a gap).
fn visit(cx: &mut AiCx<'_>, object: u32) -> bool {
    let generation = cx.mem_u32(VISIT_GENERATION);
    let Some(at) = marks::at_or_gap(&marks::current(), object, "ai clump membership bec70") else {
        return false;
    };
    if cx.mem_u32(at) == generation {
        return false;
    }
    cx.set_mem_u32(at, generation);
    true
}

/// The next object of the swarm chain after `object` (`290c80`): its block's link, none when it has no block.
fn chain_next(cx: &AiCx<'_>, object: u32) -> u32 {
    if l2::body_u32(cx, object, 0x134) != 0 {
        return NONE;
    }
    let block = l2::body_u16(cx, object, 0x13a) as i16 as i32 as u32;
    l2::body_u32(cx, object, block.wrapping_add(0xc))
}

/// `269de0` (stack 0 an object, stack 1 a clump, stack 2 an array of sixteen-byte entries, stack 3 the count word):
/// the object, its children and their siblings, in depth-first order, are judged for the clump (`269e60`, no prop,
/// the entry written at the count); one whose level reaches the clump's `+0x24` counts (the count's low word rises,
/// its high word stays). It stops at a hundred.
pub async fn recursive_clump_consider_object(cx: &mut AiCx<'_>, object: u32, clump: u32, entries: &mut [Candidate; CANDIDATES], count: &mut u32) {
    let mut parents: Vec<u32> = Vec::new();
    let mut at = object;
    loop {
        if at != NONE && (*count as u16 as i16) < 100 {
            let n = *count as u16 as i16;
            let Some(entry) = usize::try_from(n).ok().and_then(|n| entries.get_mut(n)) else {
                return crate::gap!((), "the candidate count word is negative", 0x269de0u32);
            };
            let level = clump_consider_object(cx, at, clump, NONE, Some(entry), 0).await;
            if level >= l2::clump(cx.ai, clump).o24() {
                *count = *count & 0xffff_0000 | u32::from((*count as u16).wrapping_add(1));
            }
            let child = l2::body_u32(cx, at, 0x10);
            if child != NONE {
                parents.push(at);
                at = child;
            } else {
                at = l2::body_u32(cx, at, 0xc);
            }
            continue;
        }
        // The frame returns to its caller, which takes its sibling.
        match parents.pop() {
            None => return,
            Some(parent) => at = l2::body_u32(cx, parent, 0xc),
        }
    }
}

/// What `269e60` finds: the kind (`bx`), the level (`ebp`, of which the word is the answer), and whether the
/// caller's block is left alone.
struct Judged {
    kind: u32,
    level: u32,
    skip_block: bool,
}

/// `269e60`'s body: how the clump takes the object.
async fn judge(cx: &mut AiCx<'_>, object: u32, clump: u32, prop: u32, flag: u8, stamp: bool) -> Judged {
    let mut kind: u32 = 0;
    let mut level: u32 = 0;
    let mut skip_block = false;
    let mut flag = flag;
    'body: {
        if !x::obj::object_try_and_get_and_verify_type(cx, Handle::from_raw(object), u32::MAX).await {
            break 'body;
        }
        if stamp && !visit(cx, object) {
            break 'body;
        }
        if prop != NONE {
            flag = u8::from(l2::prop(cx.ai, prop).o10() as i32 > cx.tick.tick as i32);
        }
        let at = x::obj::object_get_origin(cx, object).await;
        let (c4, c8, cc, cteam, scale) = {
            let c = l2::clump(cx.ai, clump);
            { let [x, y, z] = c.centre(); (x, y, z, c.team(), c.o2c()) }
        };
        let (dx, dy, dz) = (at[0] - c4, at[1] - c8, at[2] - cc);
        let d2 = (dz * dz + dy * dy) + dx * dx;
        // `[0x45e148]` is 10000.0 as a double: `fcomip`, then `jbe`.
        if flag == 0 && !(d2 < 10000.0) {
            break 'body;
        }
        let type_ = l2::body_u8(cx, object, 0xaa) as i8;
        let class = if (0..=12).contains(&type_) { type_ } else { -1 };
        let mut unit = class == 0;
        match class {
            1 => {
                if l2::body_u32(cx, object, 0x12c) == NONE {
                    level = 1;
                    kind = 4;
                } else {
                    unit = true;
                }
            }
            0 => unit = true,
            5 => {
                let index = cx.mem_u32(0x004e_3b44);
                let definition = l2::body_u32(cx, object, 0) & 0xffff;
                let tag = cx.mem_u32(index.wrapping_add(definition << 4).wrapping_add(8));
                let weight = f32::from_bits(cx.mem_u32(tag.wrapping_add(0xd0)));
                if weight > 0.0 {
                    let parentless = l2::body_u32(cx, object, 0x14) == NONE;
                    if parentless || (l2::body_u32(cx, object, 0x12c) >> 5) & 1 != 0 {
                        level = 3;
                        kind = 3;
                    }
                }
            }
            12 => {
                if l2::body_u32(cx, object, 0x134) == 0 {
                    let block = l2::body_u16(cx, object, 0x13a) as i16 as i32 as u32;
                    let team = l2::body_u16(cx, object, 0x12e) as i16;
                    if x::game::game_team_is_enemy(cx, team, cteam).await {
                        kind = 1;
                        level = 3;
                    } else {
                        kind = 2;
                        level = 0;
                    }
                    let swarm = l2::body_u32(cx, object, block.wrapping_add(8));
                    if swarm != NONE {
                        let mut next = {
                            crate::slot!(cx.ai, swarms, swarm).object()
                        };
                        // `290c80` walks the chain, `bec70` marks each.
                        while next != NONE {
                            let current = next;
                            next = chain_next(cx, current);
                            visit(cx, current);
                        }
                    }
                }
            }
            _ => skip_block = true,
        }
        if unit {
            // Case 0 and the actor-held case of 1.
            let flags = l2::body_u8(cx, object, 0x10a);
            let held = (flags >> 2) & 1 != 0;
            let actor = l2::body_u32(cx, object, 0x12c);
            let (team, driven) = if actor != NONE {
                (cx.actor(Handle::from_raw(actor)).team(), false)
            } else {
                let player = l2::body_u32(cx, object, 0x13c);
                if player != NONE {
                    (i16::from(cx.player(player).bytes[0xc0] as i8), true)
                } else {
                    (l2::body_u16(cx, object, 0x138) as i16, false)
                }
            };
            let apart = if team == cteam { false } else { x::game::game_team_is_enemy(cx, team, cteam).await };
            if held {
                level = 1;
                kind = if apart { 6 } else { 7 };
            } else if apart {
                level = 3;
                kind = 1;
            } else {
                kind = 2;
                if driven {
                    level = 3;
                }
            }
        }
        if flag != 0 || (level as i16) <= 0 {
            break 'body;
        }
        let x = fp::x87();
        let dist = f32::from_bits(x.store32(x.sqrt(fp::ld(&x, d2))));
        let divisor = if prop != NONE && clump_prop_acknowledged_by_someone(cx, prop) {
            scale * f32::from_bits(0x3f2a_aaab)
        } else {
            scale * f32::from_bits(0x3eaa_aaab)
        };
        level = level.wrapping_sub(cvtt(dist / divisor) as u32);
        if (level as i16) <= 0 {
            level = 0;
        }
    }
    Judged { kind, level, skip_block }
}

/// `269e60` (stack 0 an object, stack 1 a clump, stack 2 a prop or none, stack 3 a sixteen-byte block or zero, stack 4
/// a flag byte; the answer in `ax`): the level at which the clump takes the object, and its kind. With a block, the
/// object is marked visited in this generation (a visited one is a level of zero), and the block takes the kind (`+0`,
/// a word), the object (`+4`), the level (`+8`, a word) and the prop (`+0xc`), but for an object of a type the clump
/// has no rule for. A flag (or a prop whose `+0x10` is past now) skips the distance test and the level's fall with it.
pub async fn clump_consider_object(cx: &mut AiCx<'_>, object: u32, clump: u32, prop: u32, out: Option<&mut Candidate>, flag: u32) -> i16 {
    let j = judge(cx, object, clump, prop, flag as u8, out.is_some()).await;
    if let Some(block) = out
        && !j.skip_block
    {
        block[0] = block[0] & 0xffff_0000 | u32::from(j.kind as u16);
        block[3] = prop;
        block[1] = object;
        block[2] = block[2] & 0xffff_0000 | u32::from(j.level as u16);
    }
    j.level as i16
}

/// `26a210` (`eax` a clump): each of the clump's props takes from its object (when it is a unit, `+0x134`) bit
/// 7 in `+0x26` and, for a prop with `+0x23` set, bit 8 in `+0xbf`; a prop of a kind whose row word is
/// zero and whose `+4` is 1 is observed again (`25ccd0`, no eye, mode -1).
pub async fn clump_refresh_props(cx: &mut AiCx<'_>, clump: u32) {
    let mut at = l2::clump(cx.ai, clump).first_prop();
    while at != NONE {
        let prop = at;
        let (object, next) = {
            let p = l2::prop(cx.ai, prop);
            (p.object(), p.next())
        };
        at = next;
        if object != NONE {
            let flags = cx.objects.get(Handle::from_raw(object)).filter(|o| 1u32.wrapping_shl(u32::from(o.kind)) & 3 != 0).map(|_| l2::body_u32(cx, object, 0x134));
            if let Some(flags) = flags {
                let p = l2::prop_mut(cx.ai, prop);
                p.set_o26(((flags >> 7) & 1) as u8);
                if p.o23() != 0 {
                    p.set_obf(((flags >> 8) & 1) as u8);
                }
            }
        }
        let (kind, o4) = {
            let p = l2::prop(cx.ai, prop);
            (p.o2(), p.o4())
        };
        if l2::kind_row(kind, 0x26a210).0 == 0 && o4 == 1 {
            let mut block = [0u8; l2::OBS_LEN];
            block.copy_from_slice(&l2::prop(cx.ai, prop).bytes[0x58..0x58 + l2::OBS_LEN]);
            crate::perception::prop_state_refresh(cx, None, &mut block, object, -1).await;
            l2::prop_mut(cx.ai, prop).bytes[0x58..0x58 + l2::OBS_LEN].copy_from_slice(&block);
        }
    }
}

/// `26a310` (`edi` a prop, `cx` a kind, `eax` an object, `edx` a clump, stack 0 a level word): a new prop of
/// the kind for the object: it has no next prop, no references and no actor; a unit's actor, team and
/// the clump's hostility to it are taken (a swarm's from its block), the object is marked
/// (`+0xb2` bit 1), the observation is empty and the counters are zero.
pub async fn clump_new_prop_init(cx: &mut AiCx<'_>, prop: u32, kind: i16, object: u32, clump: u32, level: i16) {
    {
        let p = l2::prop_mut(cx.ai, prop);
        p.set_o2(kind);
        p.set_object(object);
        p.set_next(NONE);
        p.set_oc(level);
        p.set_o4(i16::from(l2::kind_row4(kind, 0x26a310) == 0));
        p.set_o10(NONE);
        p.set_first_ref(NONE);
    }
    let marked = cx.obj(object).field(crate::foreign::OBJECT_B2) | 2;
    cx.obj_mut(object).set_field(crate::foreign::OBJECT_B2, marked);
    let cteam = l2::clump(cx.ai, clump).team();
    let bits = 1u32.wrapping_shl(u32::from(l2::body_u8(cx, object, 0xaa)));
    let mut clear = false;
    if bits & 3 != 0 {
        let actor = l2::body_u32(cx, object, 0x12c);
        let team = l2::body_u16(cx, object, 0x138);
        let apart = x::game::game_team_is_enemy(cx, cteam, team as i16).await;
        let own = l2::body_u32(cx, object, 0x13c) != NONE;
        let p = l2::prop_mut(cx.ai, prop);
        p.set_actor(actor);
        p.set_team(team as i16);
        p.set_o23(u8::from(apart));
        p.set_o24(u8::from(!apart));
        p.set_o25(u8::from(own));
    } else if bits & 0x1000 != 0 {
        match l2::body_u32(cx, object, 0x134) {
            0 => {
                let block = l2::body_u16(cx, object, 0x13a) as i16 as i32 as u32;
                let actor = l2::body_u32(cx, object, block.wrapping_add(4));
                let team = l2::body_u16(cx, object, 0x12e) as i16;
                let apart = x::game::game_team_is_enemy(cx, cteam, team).await;
                let held = l2::body_u32(cx, object, block.wrapping_add(8)) != NONE;
                let p = l2::prop_mut(cx.ai, prop);
                p.set_actor(actor);
                p.set_team(team);
                p.set_o23(u8::from(apart));
                p.set_o24(u8::from(!apart));
                p.set_o25(0);
                p.set_o22(u8::from(held));
            }
            1 => clear = true,
            _ => {}
        }
    } else {
        clear = true;
    }
    let p = l2::prop_mut(cx.ai, prop);
    if clear {
        p.set_actor(NONE);
        p.set_team(-1);
        p.set_o23(0);
        p.set_o24(0);
        p.set_o25(0);
        p.set_o22(0);
    }
    crate::perception::empty_observation(&mut p.bytes[0x58..0x58 + l2::OBS_LEN]);
    wr16(&mut p.bytes, 0x54, 0xffff);
    wr16(&mut p.bytes, 0x56, 0xffff);
    wr32(&mut p.bytes, 0x38, NONE);
    p.set_o2c(0.0);
    p.set_o28(0.0);
    for at in [0x36, 0x53, 0x52, 0x3c, 0x30, 0x32, 0x33, 0x34, 0x35] {
        wr8(&mut p.bytes, at, 0);
    }
}

/// `26a480` (`eax` a clump, stack 0 a limit word; the answer in `ax`): the clump lets go (`26aaf0`) of each
/// prop whose level (`+0xc`) is below the limit, and says how many.
pub async fn clump_cull_props(cx: &mut AiCx<'_>, clump: u32, limit: i16) -> i16 {
    let mut count: i16 = 0;
    let mut at = l2::clump(cx.ai, clump).first_prop();
    while at != NONE {
        let prop = at;
        let (level, next) = {
            let p = l2::prop(cx.ai, prop);
            (p.oc(), p.next())
        };
        at = next;
        if level < limit {
            clump_delete_prop(cx, clump, prop).await;
            count = count.wrapping_add(1);
        }
    }
    count
}

/// `16b840` of the props array.
fn new_prop(cx: &mut AiCx<'_>) -> u32 {
    cx.ai.props.alloc(Prop::default()).map_or(NONE, |h| h.raw())
}

/// `26a4f0` (stack 0 a clump, stack 1 a level word): a new prop for the clump, none when the level is below
/// the clump's `+0x24` or there is no room. With no room, the clump that would suffer least (an idle one
/// scores by its idle time, an active one by its state, each less its limit) lets go of the props below its
/// raised limit, until a prop is made or no clump gives one.
pub async fn clump_new_prop_internal(cx: &mut AiCx<'_>, clump: u32, level: i16) -> u32 {
    if level < l2::clump(cx.ai, clump).o24() {
        return NONE;
    }
    let made = new_prop(cx);
    if made != NONE {
        return made;
    }
    let now = cx.tick.tick as i32;
    let mut count: i16 = 0;
    loop {
        let mut best = NONE;
        let mut best_score = 0.0f32;
        if cx.ai.globals.enabled() != 0 {
            let mut last = -1;
            while let Some(h) = super::next_clump(cx, last) {
                last = i32::from(h.index());
                let (budget, active, since, state) = {
                    let c = l2::clump(cx.ai, h.raw());
                    (c.o24(), c.active(), c.o20(), c.o26())
                };
                if budget >= 4 {
                    continue;
                }
                if h.index() == clump as u16 && i32::from(level) <= i32::from(budget) + 1 {
                    continue;
                }
                let score = if active == 0 {
                    let idle = now.wrapping_sub(since as i32) as f32 * cx.tick.dt * f32::from_bits(0x3b5a_740e);
                    clamp01(idle) * f32::from_bits(0x4121_999a) + f32::from_bits(0x4100_0000)
                } else {
                    clamp01((3 - i32::from(state)) as f32 * f32::from_bits(0x3eaa_aaab)) * f32::from_bits(0x4000_0000)
                };
                let total = (3 - i32::from(budget)) as f32 * f32::from_bits(0x40a0_0000) + score;
                if total > best_score {
                    best_score = total;
                    best = h.raw();
                }
            }
        }
        if best != NONE {
            let limit = {
                let c = l2::clump_mut(cx.ai, best);
                let v = c.o24().wrapping_add(1);
                c.set_o24(v);
                v
            };
            count = clump_cull_props(cx, best, limit).await;
            if count <= 0 {
                continue;
            }
            return new_prop(cx);
        }
        if count > 0 {
            return new_prop(cx);
        }
        return NONE;
    }
}

/// `26a740` (`ecx` an object, `esi` a clump): the clump takes the object as a prop: it is judged with no distance
/// test in a new visit generation (`269e60`), and a prop is made at that level (`26a780`). None when no
/// prop is made, or for an object of a type the clump has no rule for (a named gap: retail reads its stack).
pub async fn clump_new_prop(cx: &mut AiCx<'_>, object: u32, clump: u32) -> u32 {
    let generation = cx.mem_u32(VISIT_GENERATION).wrapping_add(1);
    cx.set_mem_u32(VISIT_GENERATION, generation);
    cx.mem_write(VISIT_ACTIVE, &[1]);
    let j = judge(cx, object, clump, NONE, 1, true).await;
    cx.mem_write(VISIT_ACTIVE, &[0]);
    if j.skip_block {
        return crate::gap!(NONE, "the clump's kind block for an object type it has no rule for", 0x26a740u32);
    }
    make_prop(cx, j.kind as i16, object, j.level as u16, clump).await
}

/// A prop of `kind` for `object` at `level` (`26a4f0`, then `26a310`).
async fn make_prop(cx: &mut AiCx<'_>, kind: i16, object: u32, level: u16, clump: u32) -> u32 {
    let prop = clump_new_prop_internal(cx, clump, level as i16).await;
    if prop != NONE {
        clump_new_prop_init(cx, prop, kind, object, clump, level as i16).await;
    }
    prop
}

/// `26a780` (`ebx` the guest address of a block (a kind word, the object at `+4`, a level word at `+8`),
/// stack 0 a clump): a prop for the block's object (`26a4f0`, `26a310`); its handle, none when none is made.
pub async fn f26a780(cx: &mut AiCx<'_>, block: u32, clump: u32) -> u32 {
    let mut b = [0u8; 12];
    cx.mem_read(block, &mut b);
    make_prop(cx, rd16(&b, 0) as i16, rd32(&b, 4), rd16(&b, 8), clump).await
}

/// `26a7d0` (`eax` a prop's bytes, `edx` another's): the prop's counters, its observation and its flags are
/// copied.
pub fn clump_new_prop_absorb(src: &[u8], dst: &mut [u8]) {
    let mut copy = |at: usize, len: usize| dst[at..at + len].copy_from_slice(&src[at..at + len]);
    copy(0x4, 2);
    copy(0x2c, 4);
    copy(0x28, 4);
    copy(0x58, 0x6c);
    copy(0x52, 1);
    copy(0x53, 1);
    copy(0x54, 4);
    copy(0x3e, 20);
    for at in [0x30, 0x32, 0x33, 0x34, 0x35, 0x31, 0x36] {
        copy(at, 1);
    }
    copy(0x38, 4);
}

/// `26a860` (`eax` a prop's bytes (`0xc4`), `ebx` a clump; the answer in `eax`): a copy of the prop for the
/// clump: a new prop at the source's level, made as `26a310` makes one, then given the source's counters.
pub async fn f26a860(cx: &mut AiCx<'_>, src: &[u8], clump: u32) -> u32 {
    let prop = clump_new_prop_internal(cx, clump, rd16(src, 0xc) as i16).await;
    if prop != NONE {
        clump_new_prop_init(cx, prop, rd16(src, 2) as i16, rd32(src, 8), clump, rd16(src, 0xc) as i16).await;
        clump_new_prop_absorb(src, &mut l2::prop_mut(cx.ai, prop).bytes);
    }
    prop
}

/// `26a8d0` (`eax` a prop; the answer in `eax`): a new prop reference to the prop, none when there is no room: it
/// has the prop's kind and object, no actor, track or prop yet, and is the farthest.
pub fn clump_new_prop_ref(cx: &mut AiCx<'_>, prop: u32) -> u32 {
    let (kind, state, object) = {
        let p = l2::prop(cx.ai, prop);
        (p.o2(), p.o4(), p.object())
    };
    let Some(h) = cx.ai.prop_refs.alloc(PropRef::default()) else {
        return NONE;
    };
    let r = cx.ai.prop_refs.get_mut(h).expect("a handle just made is live");
    r.set_o10(0.0);
    r.set_o0c(0);
    r.set_track(NONE);
    r.set_o1c(-1);
    r.set_object(object);
    r.set_o18(kind);
    r.set_o24(state);
    r.set_prop(NONE);
    r.set_actor(NONE);
    r.set_o28(f32::from_bits(0x7f7f_ffff));
    r.set_o27(0);
    r.set_next(NONE);
    r.set_prev(NONE);
    r.set_next_of_prop(NONE);
    r.set_prev_of_prop(NONE);
    h.raw()
}

/// `26a960` (`eax` a clump, stack 0 a prop): the prop is the clump's first, and each actor of the clump, in its
/// chain, gets a reference to it (`26a8d0`), first of the prop's references, and is told (`26aa40`).
pub async fn clump_add_prop(cx: &mut AiCx<'_>, clump: u32, prop: u32) {
    let first = l2::clump(cx.ai, clump).first_prop();
    l2::prop_mut(cx.ai, prop).set_next(first);
    l2::clump_mut(cx.ai, clump).set_first_prop(prop);
    let mut actor = l2::clump(cx.ai, clump).first_actor();
    while actor != NONE {
        let next = cx.actor(Handle::from_raw(actor)).next_in_clump();
        let r = clump_new_prop_ref(cx, prop);
        if r != NONE {
            let old = l2::prop(cx.ai, prop).first_ref();
            if old != NONE {
                l2::prop_ref_mut(cx.ai, old).set_prev_of_prop(r);
            }
            let reference = l2::prop_ref_mut(cx.ai, r);
            reference.set_next_of_prop(old);
            reference.set_prop(prop);
            l2::prop_mut(cx.ai, prop).set_first_ref(r);
            actor_add_prop_ref(cx, actor, r).await;
        }
        actor = next;
    }
}

/// `26aa40` (`eax` an actor, `edx` a prop reference): the reference is the first of the actor's, belongs to it, and
/// is as far as the actor's point `+0x238` is from the reference's object, as the x87 sums it.
pub async fn actor_add_prop_ref(cx: &mut AiCx<'_>, actor: u32, reference: u32) {
    let head = cx.actor(Handle::from_raw(actor)).prop_refs();
    if head != NONE {
        l2::prop_ref_mut(cx.ai, head).set_prev(reference);
    }
    let old = cx.actor(Handle::from_raw(actor)).prop_refs();
    l2::prop_ref_mut(cx.ai, reference).set_next(old);
    cx.actor_mut(Handle::from_raw(actor)).set_prop_refs(reference);
    let object = l2::prop_ref(cx.ai, reference).object();
    l2::prop_ref_mut(cx.ai, reference).set_actor(actor);
    let at = x::obj::object_get_origin(cx, object).await;
    let from = cx.actor(Handle::from_raw(actor)).o238();
    let x = fp::x87();
    let dx = x.sub(fp::ld(&x, from[0]), fp::ld(&x, at[0]));
    let dy = x.sub(fp::ld(&x, from[1]), fp::ld(&x, at[1]));
    let dz = x.sub(fp::ld(&x, from[2]), fp::ld(&x, at[2]));
    let sum = x.add(x.add(x.mul(dz, dz), x.mul(dx, dx)), x.mul(dy, dy));
    let distance = f32::from_bits(x.store32(x.sqrt(sum)));
    l2::prop_ref_mut(cx.ai, reference).set_o28(distance);
}

/// `26aaf0` (stack 0 a clump, stack 1 a prop): the prop's references are unlinked (`26abd0`, `26ac60`) and freed
/// with their tracks, the prop is taken out of the clump's chain and freed.
pub async fn clump_delete_prop(cx: &mut AiCx<'_>, clump: u32, prop: u32) {
    let mut at = l2::prop(cx.ai, prop).first_ref();
    while at != NONE {
        let reference = at;
        at = l2::prop_ref(cx.ai, reference).next_of_prop();
        actor_remove_prop_ref(cx, reference).await;
        clump_remove_prop_ref(cx, reference);
        let track = l2::prop_ref(cx.ai, reference).track();
        if track != NONE {
            let th = l2::handle(&cx.ai.tracks, track, "track");
            let _ = cx.ai.tracks.free(th);
        }
        let rh = l2::handle(&cx.ai.prop_refs, reference, "prop reference");
        let _ = cx.ai.prop_refs.free(rh);
    }
    let first = l2::clump(cx.ai, clump).first_prop();
    if first != NONE {
        // `link` is the word that holds the next prop: the clump's first, then each prop's `+0x14`.
        let mut from: Option<u32> = None;
        loop {
            let current = match from {
                None => l2::clump(cx.ai, clump).first_prop(),
                Some(p) => l2::prop(cx.ai, p).next(),
            };
            if current & 0xffff == prop & 0xffff {
                let after = l2::prop(cx.ai, current).next();
                match from {
                    None => l2::clump_mut(cx.ai, clump).set_first_prop(after),
                    Some(p) => l2::prop_mut(cx.ai, p).set_next(after),
                }
                break;
            }
            from = Some(current);
            if l2::prop(cx.ai, current).next() == NONE {
                break;
            }
        }
    }
    let ph = l2::handle(&cx.ai.props, prop, "prop");
    let _ = cx.ai.props.free(ph);
}

/// `26abd0` (`esi` a prop reference): the reference leaves its actor's chain, and the actor lets go of it (`1e2150`).
pub async fn actor_remove_prop_ref(cx: &mut AiCx<'_>, reference: u32) {
    let (actor, prev, next) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.actor(), r.prev(), r.next())
    };
    let this;
    if prev == NONE {
        let a = cx.actor_mut(Handle::from_raw(actor));
        this = a.prop_refs();
        a.set_prop_refs(next);
    } else {
        let p = l2::prop_ref_mut(cx.ai, prev);
        this = p.next();
        p.set_next(next);
    }
    if next != NONE {
        l2::prop_ref_mut(cx.ai, next).set_prev(prev);
    }
    crate::actors::actor_flush_prop(cx, this, Handle::from_raw(actor)).await;
    let r = l2::prop_ref_mut(cx.ai, reference);
    r.set_actor(NONE);
    r.set_prev(NONE);
    r.set_next(NONE);
}

/// `26ac60` (`ecx` a prop reference): the reference leaves its prop's chain.
pub fn clump_remove_prop_ref(cx: &mut AiCx<'_>, reference: u32) {
    let (prev, next, prop) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.prev_of_prop(), r.next_of_prop(), r.prop())
    };
    if prev == NONE {
        l2::prop_mut(cx.ai, prop).set_first_ref(next);
    } else {
        l2::prop_ref_mut(cx.ai, prev).set_next_of_prop(next);
    }
    if next != NONE {
        l2::prop_ref_mut(cx.ai, next).set_prev_of_prop(prev);
    }
    let r = l2::prop_ref_mut(cx.ai, reference);
    r.set_prop(NONE);
    r.set_prev_of_prop(NONE);
    r.set_next_of_prop(NONE);
}

/// `26ace0` (`eax` an object, stack 0 an actor, stack 1 a level word; the answer in `eax`): the actor's reference
/// to the clump's prop of the object, the prop made and linked into the clump when it has none; none when the
/// actor has no clump, no prop can be made or the actor holds no reference to it.
pub async fn clump_create_new_prop_ref(cx: &mut AiCx<'_>, object: u32, actor: Handle, level: u32) -> u32 {
    let clump = cx.actor(actor).clump();
    if clump == NONE {
        return NONE;
    }
    let mut prop = clump_get_prop_datum(cx, clump, object);
    if prop == NONE {
        prop = clump_new_prop(cx, object, clump).await;
        if prop == NONE {
            return NONE;
        }
        l2::prop_mut(cx.ai, prop).set_oc(level as u16 as i16);
        clump_add_prop(cx, clump, prop).await;
    }
    let mut at = l2::prop(cx.ai, prop).first_ref();
    while at != NONE {
        let r = l2::prop_ref(cx.ai, at);
        if r.actor() == actor.raw() {
            return at;
        }
        at = r.next_of_prop();
    }
    NONE
}

/// `26add0` (`ecx` a prop; the answer in `al`): the prop is wanted: its `+4` is at least 1, or one of its
/// references has `+0x24` of at least 1.
pub fn clump_prop_acknowledged_by_someone(cx: &AiCx<'_>, prop: u32) -> bool {
    let p = l2::prop(cx.ai, prop);
    if p.o4() >= 1 {
        return true;
    }
    let mut at = p.first_ref();
    while at != NONE {
        let r = l2::prop_ref(cx.ai, at);
        if r.o24() >= 1 {
            return true;
        }
        at = r.next_of_prop();
    }
    false
}

/// `26ae30` (stack 0 an object): the object is gone. A swarm member names the swarm's first other member
/// as its replacement. In each clump, each prop of the object takes the replacement (or, with none, the
/// clump lets go of it); a prop whose observation holds the object forgets it, and the references of a
/// swarm's props to it take the replacement. A prop of a non-unit object is the only one of its clump. A
/// biped's tracks let go of it.
pub async fn clump_handle_deleted_object(cx: &mut AiCx<'_>, object: u32) {
    let kind = l2::body_u8(cx, object, 0xaa);
    let mut swarm = false;
    let mut unit = false;
    let mut replacement = NONE;
    if kind as i8 == 0xc {
        if l2::body_u32(cx, object, 0x134) == 0 {
            let block = l2::body_u16(cx, object, 0x13a) as i16 as i32 as u32;
            let handle = l2::body_u32(cx, object, block.wrapping_add(8));
            swarm = true;
            if handle != NONE {
                let mut at = crate::slot!(cx.ai, swarms, handle).object();
                while at != NONE {
                    let next = chain_next(cx, at);
                    if at != object {
                        replacement = at;
                        break;
                    }
                    at = next;
                }
            }
        }
    } else if 1u32.wrapping_shl(u32::from(kind)) & 3 != 0 {
        unit = true;
    }
    let mut last = -1;
    while cx.ai.globals.enabled() != 0 {
        let Some(h) = super::next_clump(cx, last) else { break };
        last = i32::from(h.index());
        let clump = h.raw();
        let mut found = false;
        let mut at = l2::clump(cx.ai, clump).first_prop();
        while at != NONE {
            let prop = at;
            at = l2::prop(cx.ai, prop).next();
            if l2::prop(cx.ai, prop).object() == object {
                found = true;
                if replacement == NONE {
                    clump_delete_prop(cx, clump, prop).await;
                    if unit {
                        continue;
                    }
                    break;
                }
                l2::prop_mut(cx.ai, prop).set_object(replacement);
            } else if l2::prop(cx.ai, prop).o94() == object {
                let p = l2::prop_mut(cx.ai, prop);
                p.set_o94(NONE);
                p.set_obe(0);
                p.set_obd(0);
            }
            if swarm && l2::prop(cx.ai, prop).o22() != 0 {
                let mut r = l2::prop(cx.ai, prop).first_ref();
                while r != NONE {
                    let reference = l2::prop_ref_mut(cx.ai, r);
                    let next = reference.next_of_prop();
                    if reference.object() == object {
                        reference.set_object(replacement);
                        found = true;
                    }
                    r = next;
                }
            }
            if !found {
                continue;
            }
            if unit {
                continue;
            }
            break;
        }
    }
    if l2::body_u8(cx, object, 0xaa) == 1 {
        let tracks: Vec<Handle> = cx.ai.tracks.iter().map(|(h, _)| h).collect();
        for h in tracks {
            let t = cx.ai.tracks.get_mut(h).expect("a handle just read is live");
            if t.object() == object {
                t.set_object(NONE);
            }
        }
    }
}

/// `26b120` (`eax` a clump, `edi` an object; the answer in `eax`): the clump's prop of the object, or, for a
/// swarm member, the prop of its swarm's actor (a prop with `+0x22` set and `+0x1c` that actor), none when it has none.
pub fn clump_get_prop_datum(cx: &AiCx<'_>, clump: u32, object: u32) -> u32 {
    let mut key = NONE;
    if l2::body_u8(cx, object, 0xaa) == 0xc && l2::body_u32(cx, object, 0x134) == 0 {
        let block = l2::body_u16(cx, object, 0x13a) as i16 as i32 as u32;
        key = l2::body_u32(cx, object, block.wrapping_add(4));
    }
    let mut at = l2::clump(cx.ai, clump).first_prop();
    while at != NONE {
        let p = l2::prop(cx.ai, at);
        if p.object() == object || (p.o22() != 0 && key != NONE && key == p.actor()) {
            return at;
        }
        at = p.next();
    }
    NONE
}

/// `26b1d0` (`eax` an actor): the actor's references whose `+0x24` is not above zero leave its chain (`26abd0`)
/// and are freed.
pub async fn actor_remove_unacknowledged_prop_refs(cx: &mut AiCx<'_>, actor: u32) {
    let mut at = cx.actor(Handle::from_raw(actor)).prop_refs();
    while at != NONE {
        let reference = at;
        let (kept, next) = {
            let r = l2::prop_ref(cx.ai, reference);
            (r.o24() > 0, r.next())
        };
        at = next;
        if kept {
            continue;
        }
        actor_remove_prop_ref(cx, reference).await;
        let rh = l2::handle(&cx.ai.prop_refs, reference, "prop reference");
        let _ = cx.ai.prop_refs.free(rh);
    }
}

/// `26b290` (stack 0 a clump): the clump's state. Each of its actors' classes (`+0x328`) is counted, and tallied
/// with every class below it, then each tally is divided by the clump's actor count (`+0x10`) when it is above
/// zero. A clump of a state below 3 asks each higher state's promotion test (`26b6e0`, `26b750`, from 3
/// down); the first that says yes is its new state. Otherwise the clump's own state's function answers (`26b630`
/// to `26b700`). An answer that is not none and not the state is the new one, stamped with the tick.
pub async fn clump_update_behavior_state(cx: &mut AiCx<'_>, clump: u32) {
    let mut cumulative = [0.0f32; 13];
    let mut counts = [0.0f32; 13];
    let mut at = l2::clump(cx.ai, clump).first_actor();
    while at != NONE {
        let (class, next) = {
            let a = cx.actor(Handle::from_raw(at));
            (i32::from(a.o328()), a.next_in_clump())
        };
        if !(0..13).contains(&class) {
            // `26b35c`: retail adds to the tallies `0..=class` and `class` of its stack arrays with no
            // bound; the adds past the thirteen land on other locals, which the port does not have.
            crate::gap!((), "26b290: an actor's class outside the thirteen tallies; the adds past them are dropped", 0x26b35cu32);
        }
        for v in cumulative.iter_mut().take((class + 1).clamp(0, 13) as usize) {
            *v += 1.0;
        }
        if let Some(c) = usize::try_from(class).ok().and_then(|c| counts.get_mut(c)) {
            *c += 1.0;
        }
        at = next;
    }
    let (n, state) = {
        let c = l2::clump(cx.ai, clump);
        (c.count(), c.o26())
    };
    if n > 0 {
        let n = f32::from(n);
        for v in cumulative.iter_mut().chain(counts.iter_mut()) {
            *v /= n;
        }
    }
    let mut answer: Option<u16> = None;
    if state < 3 {
        let mut i: i16 = 3;
        loop {
            let moves = match i - 1 {
                1 => x::ai::clump_state_searching_override(cx, clump, &mut counts, &mut cumulative).await,
                2 => x::ai::clump_state_attacking_override(cx, clump, &mut counts, &mut cumulative).await,
                _ => false,
            };
            if moves {
                answer = Some(i as u16);
                break;
            }
            i -= 1;
            if i <= state {
                break;
            }
        }
    }
    let new = match answer {
        Some(a) => a,
        None => match state {
            0 => x::ai::clump_state_idle_next_state(cx, clump, &mut counts, &mut cumulative).await,
            1 => x::ai::clump_state_postcombat_next_state(cx, clump, &mut counts, &mut cumulative).await,
            2 => x::ai::clump_state_searching_next_state(cx, clump, &mut counts, &mut cumulative).await,
            3 => x::ai::clump_state_attacking_next_state(cx, clump, &mut counts, &mut cumulative).await,
            // `26b5f7`: `call [state * 12 + 0x470fb4]` calls whatever word lies past the four rows,
            // with pointers to the tallies on its stack; the port calls nothing and answers none.
            _ => crate::gap!(0xffff, "26b290: a clump state past the four rows of the table at 0x470fb4", 0x26b5f7u32),
        },
    };
    if new != 0xffff && new as i16 != state {
        let now = cx.tick.tick;
        let c = l2::clump_mut(cx.ai, clump);
        c.set_o28(now);
        c.set_o26(new as i16);
    }
}

#[cfg(test)]
mod tests;
