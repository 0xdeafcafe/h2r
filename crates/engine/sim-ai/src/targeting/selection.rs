//! Target selection (lane 24): `266640` to `267a80`. `266640` is one step of the actor update: it grades the
//! actor's prop references, takes the best as its target, runs `266540` and `2662f0` (lane 23's), and tracks the
//! player the actor is facing. Its helpers grade a reference (`267180`), settle a track's float (`2672e0`),
//! and measure how a point lies against a line (`267a80`).
//!
//! The fields `266640` writes in the actor are `+0x324` to `+0x327` (tallies, cleared each pass), `+0x328` (the
//! best reference's level), `+0x32c` (the reference that has it), `+0x338` (the target, through `267770`),
//! `+0x340`, `+0x30e` (the word that counts ticks of a driver facing the actor) and `+0x31c`, `+0x31e`, `+0x320`
//! (the player it is facing, with two counters).

use sim_world::Handle;

use crate::actor_helpers;
use crate::actors;
use crate::cx::AiCx;
use crate::entry::Port;
use crate::fp;
use crate::l2::{self, NONE, rd8, rd16, rd32, rdf, wrf};
use crate::notices;
use crate::perception;
use crate::x;

#[cfg(test)]
mod tests;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x266640, "targeting::selection::actor_situation_update"),
    (0x267180, "targeting::selection::set_prop_class"),
    (0x2672e0, "targeting::selection::set_awareness"),
    (0x267370, "targeting::selection::actor_get_inherent_scariness"),
    (0x2676d0, "targeting::selection::actor_has_scary_weapon"),
    (0x267700, "targeting::selection::set_scariness"),
    (0x267770, "targeting::selection::actor_perception_set_target"),
    (0x267840, "targeting::selection::actor_perception_friend_prop_is_attacking"),
    (0x267a80, "targeting::selection::actor_perception_aiming_vector_test_blockage"),
];

/// Functions of this module called from outside the AI: none. The guest's callers of `266640`, `267370`, `267840`
/// and `267a80` are the AI's own, which reach the ports through `x::ai`.
pub const ENTRIES: &[crate::entry::Entry] = &[];

/// `[0x4e3b44]`: the tag index, 16 bytes a tag with its definition at `+8`.
const TAG_INDEX: u32 = 0x004e_3b44;
/// `[0x4e034c]`: the globals tag.
const GLOBALS_TAG: u32 = 0x004e_034c;

/// The definition of the tag `handle` names, as `[[0x4e3b44] + (handle & 0xffff) * 16 + 8]`.
fn definition(cx: &mut AiCx, handle: u32) -> u32 {
    let tags = cx.mem_u32(TAG_INDEX);
    cx.mem_u32(tags.wrapping_add((handle & 0xffff) << 4).wrapping_add(8))
}

fn mem_f32(cx: &mut AiCx, at: u32) -> f32 {
    f32::from_bits(cx.mem_u32(at))
}

fn mem_u16(cx: &mut AiCx, at: u32) -> u16 {
    let mut b = [0u8; 2];
    cx.mem_read(at, &mut b);
    u16::from_le_bytes(b)
}

/// A guest vector of three floats.
fn vec3(cx: &mut AiCx, at: u32) -> [f32; 3] {
    [0, 4, 8].map(|o| mem_f32(cx, at.wrapping_add(o)))
}

/// The track block (`+0x70` of the track, `0xb4` bytes) of the track in the slot `track` names.
fn block<'a>(cx: &'a AiCx<'_>, track: u32) -> &'a [u8] {
    l2::track_block(l2::track(cx.ai, track))
}

/// A vector of three floats of an object's body.
fn body_vec(cx: &AiCx, object: u32, at: u32) -> [f32; 3] {
    [0, 4, 8].map(|o| l2::body_f32(cx, object, at + o))
}

/// `267180` (`edi` a prop reference): the level of the reference, 0 to 12, and the track block's word `+0` is
/// set to it (`ax`). A reference at state 0, or of a kind but 1 and 6, is 0. Otherwise 1 when its observation's
/// byte `+0x5e` is set, 12 when the track block's byte `+0x2a` is. States 1 and 2 are 6 for a reference whose
/// byte `+0x27` is below 1, 11 under 1 in `+0x28`, else 7 under 12 and 6 beyond; the block's signed byte `+0x39`
/// above 2 stops there, else 8 for an observation whose byte `+0x63` is clear, 9 for a `+0x39` above 1 and 10
/// for one that is not. States 3 and up are 2 when the block's byte `+0x69` is set, 3 for its byte `+0x88`, else
/// 5 when the ticks since its `+0x10` (as seconds) are under 1 and its word `+0` is 5 or more, else 4.
///
/// The retail code reads a reference with no track through the null pointer (zeros); a state below 0 answers
/// whatever the caller's `ecx` held: both are named gaps and answer 0.
pub fn set_prop_class(cx: &mut AiCx, reference: u32) -> u16 {
    let (track, state, kind, o27, o28) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.track(), r.o24(), r.o18(), r.o27(), r.o28())
    };
    let track = (track != NONE).then_some(track);
    let blk8 = |cx: &AiCx, at: usize| match track {
        Some(t) => rd8(block(cx, t), at),
        None => crate::gap!(0u8, "267180 reads the track block of a reference that has none", 0x267180),
    };
    let level: u16 = if state == 0 || (kind != 1 && kind != 6) {
        0
    } else {
        let obs = perception::f25d690(cx, reference);
        if rd8(obs.bytes(cx.ai), 0x5e) != 0 {
            1
        } else if blk8(cx, 0x2a) != 0 {
            0xc
        } else if (1..=2).contains(&state) {
            if (o27 as i8) < 1 {
                6
            } else if f32::from_bits(0x3f80_0000) > o28 {
                0xb
            } else {
                let mut level: u16 = 6;
                if f32::from_bits(0x4140_0000) > o28 {
                    level = 7;
                }
                let b39 = blk8(cx, 0x39) as i8;
                if b39 > 2 {
                    level
                } else if rd8(obs.bytes(cx.ai), 0x63) == 0 {
                    8
                } else if b39 > 1 {
                    9
                } else {
                    0xa
                }
            }
        } else if state < 3 {
            crate::gap!(0u16, "267180 of a reference whose state is below zero", 0x267180)
        } else if blk8(cx, 0x69) != 0 {
            2
        } else if blk8(cx, 0x88) != 0 {
            3
        } else {
            let t = track.expect("a track (byte +0x88 above was read from one)");
            let since = cx.tick.tick.wrapping_sub(rd32(block(cx, t), 0x10)) as i32;
            let seconds = since as f32 * cx.tick.dt;
            if f32::from_bits(0x3f80_0000) > seconds && (rd16(block(cx, t), 0) as i16) >= 5 { 5 } else { 4 }
        }
    };
    if let Some(t) = track {
        l2::wr16(l2::tb(cx, t), 0, level);
    }
    level
}

/// `2672e0` (`eax` a track block, stack 0 a prop reference): the track block's float `+0x54` is held to 1, then
/// settles toward a target: 1 for a block whose byte `+0x2a` is set, else for a reference whose byte `+0x27` is 2
/// or more 0.3, 0.6 or 0.8 by the block's byte `+0x39` (3, 2, else) and 0 at 4, else 0. A target at or above the
/// float replaces it; a lower one is `0.005 * target + 0.995 * float`.
pub fn set_awareness(cx: &mut AiCx, track: u32, reference: u32) {
    let o27 = l2::prop_ref(cx.ai, reference).o27() as i8;
    let blk = l2::tb(cx, track);
    let one = f32::from_bits(0x3f80_0000);
    if rdf(blk, 0x54) > one {
        wrf(blk, 0x54, one);
    }
    let target = if rd8(blk, 0x2a) != 0 {
        one
    } else if o27 >= 2 {
        match rd8(blk, 0x39) as i8 {
            4 => 0.0,
            3 => f32::from_bits(0x3e99_999a),
            2 => f32::from_bits(0x3f19_999a),
            _ => f32::from_bits(0x3f4c_cccd),
        }
    } else {
        0.0
    };
    let current = rdf(blk, 0x54);
    let settled = if target >= current {
        target
    } else {
        target * f32::from_bits(0x3ba3_d700) + current * f32::from_bits(0x3f7e_b852)
    };
    wrf(blk, 0x54, settled);
}

/// `267370` (stack 0 a unit; `xmm0` a float): how far ahead a unit sees what it must act on: the sum, in order,
/// of the unit's actor's character's first element's float `+8` (`1e4990`) or, for a unit with no actor that has
/// a driver link (`+0x13c`) and a globals block, that block's float `+0x160`; then the definition's float `+0x238`
/// of the parent vehicle's seat (the block at `+0x1cc`, `0xb0` a seat, float `+0x38`) when the unit rides one,
/// and of each of the two weapons (the actor's held one, `1e1f20`, or the unit's slot `+0x212`; the slot
/// `+0x213`), and the globals block's float `+0x164` when the actor's byte `+0x225` is set. 0 for none, for a
/// unit whose byte `+0x10a` has bit 2, and for an object of a type other than 0 and 1.
pub async fn actor_get_inherent_scariness(cx: &mut AiCx<'_>, unit: u32) -> f32 {
    if unit == NONE {
        return 0.0;
    }
    let globals = cx.mem_u32(GLOBALS_TAG);
    let count = cx.mem_u32(globals.wrapping_add(0xc8)) as i32;
    let table = if count > 0 { cx.mem_u32(globals.wrapping_add(0xcc)) } else { 0 };
    if (l2::body_u8(cx, unit, 0x10a) >> 2) & 1 != 0 {
        return 0.0;
    }
    let kind = l2::body_u8(cx, unit, 0xaa);
    if (1u32 << (kind & 31)) & 3 == 0 {
        return 0.0;
    }
    let link = l2::body_u32(cx, unit, 0x12c);
    let mut sum = 0.0f32;
    let mut holder: Option<Handle> = None;
    let first = if link != NONE {
        let actor = Handle::from_raw(link);
        let character = cx.actor(actor).character();
        let element = actors::f1e4990_pointer(cx, character);
        sum = mem_f32(cx, element.wrapping_add(8));
        holder = Some(actor);
        actors::held_weapon_of_actor(cx, actor)
    } else {
        let slot = i16::from(l2::body_u8(cx, unit, 0x212) as i8);
        let weapon = x::unit::unit_inventory_get_weapon(cx, Handle::from_raw(unit), slot).await;
        if l2::body_u32(cx, unit, 0x13c) != NONE && table != 0 {
            sum = mem_f32(cx, table.wrapping_add(0x160));
        }
        weapon
    };
    let slot = i16::from(l2::body_u8(cx, unit, 0x213) as i8);
    let second = x::unit::unit_inventory_get_weapon(cx, Handle::from_raw(unit), slot).await;
    let parent = l2::body_u32(cx, unit, 0x14);
    if parent != NONE && l2::body_u8(cx, parent, 0xaa) == 1 {
        let seat = l2::body_u16(cx, unit, 0x1fc) as i16;
        if seat != -1 {
            let def = l2::body_u32(cx, parent, 0);
            let data = definition(cx, def);
            let seats = cx.mem_u32(data.wrapping_add(0x1cc));
            let at = seats.wrapping_add((i32::from(seat) as u32).wrapping_mul(0xb0)).wrapping_add(0x38);
            sum += mem_f32(cx, at);
        }
    }
    for weapon in [first, second] {
        if weapon != NONE {
            let def = l2::body_u32(cx, weapon, 0);
            let data = definition(cx, def);
            sum += mem_f32(cx, data.wrapping_add(0x238));
        }
    }
    if let Some(actor) = holder {
        if cx.actor(actor).o225() != 0 && table != 0 {
            sum += mem_f32(cx, table.wrapping_add(0x164));
        }
    }
    sum
}

/// `2676d0` (`eax` an actor; `al`): whether the actor has a unit and `2675f0` holds for it.
pub fn actor_has_scary_weapon(cx: &AiCx, actor: u32) -> bool {
    let unit = cx.actor(Handle::from_raw(actor)).unit();
    unit != NONE && perception::unit_has_scary_weapon(cx, unit)
}

/// `267700` (`eax` an actor, `edx` a prop, `edi` a track block, stack 0 a prop reference): the block's float `+0x60`
/// is what the prop's own actor's float `+0x2cc` (or, for a prop with none, `267370` of the reference's object)
/// has over the actor's own, held to 0.
pub async fn set_scariness(cx: &mut AiCx<'_>, actor: Handle, prop: u32, track: u32, reference: u32) {
    let holder = l2::prop(cx.ai, prop).actor();
    let theirs = if holder != NONE {
        cx.actor(Handle::from_raw(holder)).o2cc()
    } else {
        let object = l2::prop_ref(cx.ai, reference).object();
        actor_get_inherent_scariness(cx, object).await
    };
    let over = theirs - cx.actor(actor).o2cc();
    wrf(l2::tb(cx, track), 0x60, if 0.0 > over { 0.0 } else { over });
}

/// `267770` (`eax` a prop reference, stack 0 an actor): the actor's target (`+0x338`) becomes the reference; the
/// float `+0x3c` of the track block of the old target and of the new one is made `265d30` of the actor and the
/// reference, for a reference that has a track.
pub async fn actor_perception_set_target(cx: &mut AiCx<'_>, reference: u32, actor: Handle) {
    let old = cx.actor(actor).o338();
    cx.actor_mut(actor).set_o338(reference);
    for r in [old, reference] {
        if r == NONE {
            continue;
        }
        let track = l2::prop_ref(cx.ai, r).track();
        if track != NONE {
            let score = super::f265d30_scored(cx, actor, r).await;
            wrf(l2::tb(cx, track), 0x3c, score);
        }
    }
}

/// `267840` (`eax` a prop reference, stack 0 an actor, stack 1 a pointer to three floats, `out`; `ret 8`): whether
/// the actor may take the reference's place. A prop whose byte `+0x22` is set: no. A prop whose byte `+0x25` is
/// clear: `1e1e50` of the prop's actor (none: no), which gives the vector. Otherwise the reference's object must
/// be driven by a player that has a slot (`+0x13c`, `1c8180`); `out` is made the object's vector `+0x168`
/// (`cb7e0`), and the answer is yes when the observation's byte `+0x63` is set or the slot's tick `+0xc` is under
/// 2.5 seconds ago. Else, an actor whose tally `+0x324` is above zero says yes to the first of its references at
/// state 1 or more, of a hostile prop, whose observation lies from the reference's in a direction (unit vector
/// of the difference, the length above zero) whose dot with `out` is above 0.5.
pub async fn actor_perception_friend_prop_is_attacking(cx: &mut AiCx<'_>, reference: u32, actor: Handle, out: &mut [f32; 3]) -> bool {
    let (prop, ref_object) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.prop(), r.object())
    };
    let obs = perception::f25d690(cx, reference);
    let (o22, o25, holder, prop_object) = {
        let p = l2::prop(cx.ai, prop);
        (p.o22(), p.o25(), p.actor(), p.object())
    };
    if o22 != 0 {
        return false;
    }
    if o25 == 0 {
        if holder == NONE {
            return false;
        }
        let (answer, vector) = actor_helpers::actor_attacking_target(cx, Handle::from_raw(holder)).await;
        if let Some(v) = vector {
            *out = v;
        }
        return answer;
    }
    let driver = l2::body_u32(cx, prop_object, 0x13c);
    if driver == NONE {
        return false;
    }
    let Some(slot) = notices::ai_player_state_get(cx, driver) else {
        return false;
    };
    let near = if rd8(obs.bytes(cx.ai), 0x63) == 0 {
        let ticks = l2::ticks(cx, f32::from_bits(0x4020_0000));
        let stamp = cx.ai.player_slot(slot).o0c();
        (cx.tick.tick.wrapping_sub(stamp) as i32) < ticks
    } else {
        true
    };
    *out = body_vec(cx, ref_object, 0x168);
    if near {
        return true;
    }
    if (cx.actor(actor).o324() as i8) <= 0 {
        return false;
    }
    let from = rd_vec4(obs.bytes(cx.ai));
    let mut at = cx.actor(actor).prop_refs();
    while at != NONE {
        let current = at;
        let (next, state, other_prop) = {
            let r = l2::prop_ref(cx.ai, current);
            (r.next(), r.o24(), r.prop())
        };
        at = next;
        if state < 1 || l2::prop(cx.ai, other_prop).o23() == 0 {
            continue;
        }
        let to = rd_vec4(perception::f25d690(cx, current).bytes(cx.ai));
        let mut direction = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
        let length = x::math::f30bf0(cx, &mut direction);
        if !(length > 0.0) {
            continue;
        }
        let dot = out[2] * direction[2] + out[1] * direction[1] + out[0] * direction[0];
        if dot > f32::from_bits(0x3f00_0000) {
            return true;
        }
    }
    false
}

/// The position of an observation block: three floats at `+4`.
fn rd_vec4(block: &[u8]) -> [f32; 3] {
    l2::rd_vec(block, 4)
}

/// `267a80` (`edx` a point, `esi` a start, `edi` a direction: guest pointers to three floats each, read; `ecx` a
/// pointer to a float, `distance`; stack 0 a pointer to three floats, `vector`; either may be none): how the point
/// lies against the line from the start along the direction, in the plane of the first two coordinates, the code
/// in `eax` (0 to 2). `distance` is made 0 and then the length of the difference; `vector` is made the zero
/// vector and then the difference less its part along the direction, negated. A direction shorter than `1e-4`
/// (on the x87), or whose rounded length is not above 0, gives 0; so does a difference whose part along the
/// direction is not above 0.866 of its length. Else the code is 2 when the third coordinate `z` of the rest is
/// above -0.5 and under 0.9, 1 when above -0.8 and under 1.2, 0 otherwise; and only for a rest whose square
/// of the first two under 0.36 is the code, or 1 under 1.21, else 0.
pub fn actor_perception_aiming_vector_test_blockage(
    cx: &mut AiCx,
    point: u32,
    start: u32,
    direction: u32,
    mut distance: Option<&mut f32>,
    vector: Option<&mut [f32; 3]>,
) -> u32 {
    if let Some(d) = distance.as_deref_mut() {
        *d = 0.0;
    }
    let mut vector = vector;
    if let Some(v) = vector.as_deref_mut() {
        *v = fp::ZERO;
    }
    let dir = vec3(cx, direction);
    let x = fp::x87();
    let sum = x.add(x.mul(fp::ld(&x, dir[1]), fp::ld(&x, dir[1])), x.mul(fp::ld(&x, dir[0]), fp::ld(&x, dir[0])));
    let root = x.sqrt(sum);
    let length = f32::from_bits(x.store32(root));
    let epsilon = fp::ld(&x, f32::from_bits(0x38d1_b717));
    if fp::above(&x, epsilon, x.abs(root)) {
        return 0;
    }
    if !(length > 0.0) {
        return 0;
    }
    let inverse = f32::from_bits(0x3f80_0000) / length;
    let unit = [inverse * dir[0], dir[1] * inverse];
    let (p, s) = (vec3(cx, point), vec3(cx, start));
    let dx = f32::from_bits(x.store32(x.sub(fp::ld(&x, p[0]), fp::ld(&x, s[0]))));
    let dz = p[2] - s[2];
    let dy = f32::from_bits(x.store32(x.sub(fp::ld(&x, p[1]), fp::ld(&x, s[1]))));
    let sum = x.add(x.mul(fp::ld(&x, dy), fp::ld(&x, dy)), x.mul(fp::ld(&x, dx), fp::ld(&x, dx)));
    let reach = f32::from_bits(x.store32(x.sqrt(sum)));
    if let Some(d) = distance {
        *d = reach;
    }
    let threshold = reach * f32::from_bits(0x3f5d_b3d7);
    let along = dy * unit[1] + dx * unit[0];
    if !(along > threshold) {
        return 0;
    }
    let back = 0.0f32 - along;
    let rest = [dir[0] * back + dx, dir[1] * back + dy, dir[2] * back + dz];
    if let Some(v) = vector {
        *v = [0.0f32 - rest[0], 0.0f32 - rest[1], 0.0f32 - rest[2]];
    }
    let code = if rest[2] > f32::from_bits(0xbf00_0000) && f32::from_bits(0x3f66_6666) > rest[2] {
        2
    } else if rest[2] > f32::from_bits(0xbf4c_cccd) && f32::from_bits(0x3f99_999a) > rest[2] {
        1
    } else {
        return 0;
    };
    let square = rest[1] * rest[1] + rest[0] * rest[0];
    if f32::from_bits(0x3eb8_51ec) > square {
        code
    } else if f32::from_bits(0x3f9a_e148) > square {
        1
    } else {
        0
    }
}

/// `266640` (stack 0 an actor; `AI_SELECT_INTEREST`): one step of the actor update. The actor's tallies
/// (`+0x324` to `+0x333`) are cleared; over its prop references in list order, a reference at state 1 or more
/// with a track whose observation's byte `+0x5e` is clear takes the greatest level (`267180`, `+0x328` and `+0x32c`
/// keep the greatest and its reference); a hostile prop's reference settles the track's float (`2672e0`) and
/// its excess (`267700`) and counts in `+0x324` (`+0x325` when its byte `+0x27` is above 0); a reference of
/// kind 2 to a not hostile prop counts in `+0x326` when it is within 8, or the observation's byte `+0x62` is
/// set and it shares its object with the object's actor's target, and in `+0x327` when the block's word `+6`
/// is 0 or 1 and the reference is within 3. Every reference with a track (the tallies' references or not)
/// offers its block's float `+0x3c`: the greatest above 0 is the new target (`267770` when it is not the
/// old one). Then `266540`, `+0x340` cleared, `2662f0`.
///
/// Then a driver facing the actor (`+0x30c`, set by `264940`) at a level below 8, whose player slot has not
/// been noticed for 3 ticks' seconds, counts `+0x30e` up; at the character's two limits (`1e4a90`: seconds
/// to ticks; 3 and 15 seconds of ticks by default) the unit is told `0xa8` and `0xa9` for the player.
///
/// Last, the actor's target object (`+0x26c`) and unit must exist, the actor's team be allied as
/// `bfe60` or `15e020` say, and the target's definition kind (`+0x1f0`) 0, 1 or 4. Then over each player with
/// an AI slot and a unit not in a seat, while the actor's `+0x31c` is none or that slot, a score builds up from
/// the distance, the player's heading, and the way the player's unit faces the actor, and `+0x31c` takes the
/// slot, `+0x31e` and `+0x320` counting ticks of it being faced and of it being lost (`+0x320`, cleared when the
/// player stays unremarkable for `4` seconds or `+0x31e` falls short of `2` seconds). A player with none of that
/// clears the lock when it is this slot's. A state that cannot hold clears `+0x31c` (none), `+0x31e`, `+0x320`.
pub async fn actor_situation_update(cx: &mut AiCx<'_>, actor: Handle) {
    cx.actor_mut(actor).bytes[0x324..0x334].fill(0);
    let mut best_level: i16 = 0;
    let mut best_level_ref = NONE;
    let mut best_score_ref = NONE;
    let mut best_score = 0.0f32;
    let mut at = cx.actor(actor).prop_refs();
    while at != NONE {
        let current = at;
        let (next, track, state, kind, prop, o27, o28, object) = {
            let r = l2::prop_ref(cx.ai, current);
            (r.next(), r.track(), r.o24(), r.o18(), r.prop(), r.o27(), r.o28(), r.object())
        };
        at = next;
        let has_track = track != NONE;
        let obs = perception::f25d690(cx, current);
        if state >= 1 {
            if !has_track {
                continue;
            }
            if rd8(obs.bytes(cx.ai), 0x5e) == 0 {
                let level = set_prop_class(cx, current) as i16;
                if level > best_level {
                    best_level = level;
                    best_level_ref = current;
                }
                if l2::prop(cx.ai, prop).o23() != 0 {
                    set_awareness(cx, track, current);
                    set_scariness(cx, actor, prop, track, current).await;
                    let a = cx.actor_mut(actor);
                    if (o27 as i8) >= 1 {
                        a.set_o325(a.o325().wrapping_add(1));
                    }
                    a.set_o324(a.o324().wrapping_add(1));
                } else if kind == 2 {
                    let link = l2::body_u32(cx, object, 0x12c);
                    let other = (link != NONE).then(|| Handle::from_raw(link));
                    let mut same = false;
                    if f32::from_bits(0x4100_0000) > o28 {
                        same = true;
                    } else if rd8(obs.bytes(cx.ai), 0x62) != 0 {
                        if let Some(other) = other {
                            let mine = cx.actor(actor).o338();
                            let theirs = cx.actor(other).o338();
                            if mine != NONE && theirs != NONE {
                                same = l2::prop_ref(cx.ai, mine).object() == l2::prop_ref(cx.ai, theirs).object();
                            }
                        }
                    }
                    let mut near = false;
                    let w = rd16(block(cx, track), 6);
                    if w == 0 || w == 1 {
                        near = f32::from_bits(0x4040_0000) > o28;
                    }
                    let a = cx.actor_mut(actor);
                    if same {
                        a.set_o326(a.o326().wrapping_add(1));
                    }
                    if near {
                        a.set_o327(a.o327().wrapping_add(1));
                    }
                }
            }
        }
        if has_track {
            let score = rdf(block(cx, track), 0x3c);
            if score > best_score {
                best_score = score;
                best_score_ref = current;
            }
        }
    }
    cx.actor_mut(actor).set_o328(best_level);
    let target = cx.actor(actor).o338();
    cx.actor_mut(actor).set_o32c(best_level_ref);
    if best_score_ref != target {
        actor_perception_set_target(cx, best_score_ref, actor).await;
    }
    x::ai::actor_target_update(cx, actor).await;
    cx.actor_mut(actor).set_o340(0);
    x::ai::actor_situation_combat_status_update(cx, actor).await;

    facing_driver(cx, actor).await;
    face_player(cx, actor).await;
}

/// `266640`'s second part (`266915` to `266a5b`): the driver of a unit that faces the actor is told after the
/// character's limits of ticks.
async fn facing_driver(cx: &mut AiCx<'_>, actor: Handle) {
    let (flag, index, level) = {
        let a = cx.actor(actor);
        (a.o30c(), a.o310() as i16, a.level2())
    };
    let mut counting = false;
    // `26692d`: retail takes slots 0 and 1 (`cmp ax, 2`), its block's two; here every slot of the store.
    if flag != 0 && (0..cx.ai.player_slot_count() as i16).contains(&index) && level < 8 {
        let slot = cx.ai.player_slot(index as usize);
        let stamp = slot.o0c();
        let held_back = if (stamp as i32) > 0 {
            let since = cx.tick.tick.wrapping_sub(stamp) as i32;
            since <= i32::from(cx.tick.rate_hz as i16).wrapping_mul(3)
        } else {
            false
        };
        if !held_back {
            counting = true;
            let rate = i32::from(cx.tick.rate_hz as u16);
            let (mut first, mut second) = (rate.wrapping_mul(3), rate.wrapping_mul(15));
            let character = cx.actor(actor).character();
            let element = actor_helpers::character_definition_vocalization_properties_get(cx, character);
            if element != 0 {
                let a = mem_f32(cx, element);
                first = x::game::game_seconds_to_ticks_round(cx, a);
                let b = mem_f32(cx, element.wrapping_add(4));
                second = x::game::game_seconds_to_ticks_round(cx, b);
            }
            let n = cx.actor(actor).o30e().wrapping_add(1);
            cx.actor_mut(actor).set_o30e(n);
            let kind = if n == first as u16 {
                Some(0xa8)
            } else if n == second as u16 {
                Some(0xa9)
            } else {
                None
            };
            if let Some(kind) = kind {
                let player = slot.player();
                if player != NONE {
                    let unit = cx.player(player).unit();
                    x::ai::actor_say(cx, kind, actor, None, unit, NONE).await;
                }
            }
        }
    }
    if !counting {
        cx.actor_mut(actor).set_o30e(0);
    }
}

/// The lock on a player is let go: `+0x31e` and `+0x320` zero, `+0x31c` none.
fn release(cx: &mut AiCx, actor: Handle) {
    let a = cx.actor_mut(actor);
    a.set_o31e(0);
    a.set_o320(0);
    a.set_o31c(-1);
}

/// `266640`'s last part (`266a5b` to `267176`): which player the actor is facing.
async fn face_player(cx: &mut AiCx<'_>, actor: Handle) {
    let (held, unit, team) = {
        let a = cx.actor(actor);
        (a.o26c(), a.unit(), a.team())
    };
    if held == NONE || unit == NONE {
        return release(cx, actor);
    }
    let allied = if team == 1 {
        true
    } else if team == -1 {
        false
    } else {
        match cx.engine_mode() {
            1 => (0..16).contains(&team) && x::game::fbfe60(cx, i32::from(team) * 16 + 1),
            2 => !x::game::game_engine_team_is_enemy(cx, (held & 0xffff_0000) | u32::from(team as u16), 1u32).await,
            _ => false,
        }
    };
    if !allied {
        return release(cx, actor);
    }
    let def = l2::body_u32(cx, held, 0);
    let data = definition(cx, def);
    let kind = mem_u16(cx, data.wrapping_add(0x1f0)) as i16;
    if kind != 0 && kind != 1 && kind != 4 {
        return release(cx, actor);
    }
    let players: Vec<Handle> = cx.players.players.iter().map(|(h, _)| h).collect();
    for player in players {
        player_step(cx, actor, player.raw(), held).await;
    }
}

/// Where `266640`'s scoring of one player goes next (the labels of `266f93` to `267115`).
#[derive(Clone, Copy, PartialEq)]
enum Goto {
    /// `26705f`: no score, the lock counts down.
    Lost,
    /// `266fb3`: the distance adds to the score.
    Distance,
    /// `26700e`: a score above zero locks on.
    Score,
    /// `267065`: the lock counts the ticks it has been without a score.
    Count,
    /// `2670df`: the lock counts a tick of being faced.
    Faced,
}

/// One pass of `266b70`'s loop body for the player `player`, the actor's target object being `held`.
async fn player_step(cx: &mut AiCx<'_>, actor: Handle, player: u32, held: u32) {
    // `266b70` to `266b94`: `1c8180` in line, over the block's two (`266b8b`: `cmp eax, 2`); here every slot.
    let slot = notices::ai_player_state_get(cx, player);
    let lo = slot.map_or(NONE, |i| i as u32) as u16;
    let ticks2 = l2::ticks(cx, f32::from_bits(0x4000_0000));
    let Some(_) = slot else {
        return lose(cx, actor, lo);
    };
    let unit = cx.player(player).unit();
    if unit == NONE {
        return lose(cx, actor, lo);
    }
    let lock = cx.actor(actor).o31c();
    if lock != -1 && lock as u16 != lo {
        return;
    }
    if l2::body_u16(cx, unit, 0x1fc) as i16 != -1 {
        return lose(cx, actor, lo);
    }
    // The player's unit's forward vector in the world (`s40`), by the frame it is carried in.
    let parent = l2::body_u32(cx, unit, 0x14);
    let v = body_vec(cx, unit, 0x70);
    let forward = if parent == NONE {
        v
    } else {
        let node = i32::from(l2::body_u8(cx, unit, 0x18) as i8);
        let base = node.wrapping_mul(0x34).wrapping_add(i32::from(l2::body_u16(cx, parent, 0x116) as i16)) as u32;
        let m = |cx: &AiCx, o: u32| l2::body_f32(cx, parent, base.wrapping_add(o));
        [
            m(cx, 0x1c) * v[2] + m(cx, 0x10) * v[1] + m(cx, 4) * v[0],
            m(cx, 0x20) * v[2] + m(cx, 0x14) * v[1] + m(cx, 8) * v[0],
            m(cx, 0x24) * v[2] + m(cx, 0x18) * v[1] + m(cx, 0xc) * v[0],
        ]
    };
    // The direction from the player's unit to the actor, and how far.
    let position = x::obj::object_get_origin(cx, unit).await;
    let at = cx.actor(actor).o238();
    let mut to = [at[0] - position[0], at[1] - position[1], at[2] - position[2]];
    let len = x::math::f30bf0(cx, &mut to);
    let s13 = {
        let a = cx.actor(actor);
        a.o31c() == lo as i16 && a.o31e() > ticks2 as i16
    };
    let mut keep = true;
    if !(len > 0.0) {
        return;
    }
    let reference = perception::prop_ref_get_by_object_index(cx, unit, actor, false).await;
    let velocity = body_vec(cx, unit, 0x88);
    let held_velocity = body_vec(cx, held, 0x88);
    let mut heading = velocity;
    let mut relative = [velocity[0] - held_velocity[0], velocity[1] - held_velocity[1], velocity[2] - held_velocity[2]];
    let mut s20 = 0.0f32;
    if x::math::f30bf0(cx, &mut heading) > 0.0 {
        s20 = heading[2] * to[2] + heading[1] * to[1] + heading[0] * to[0];
    }
    if x::math::f30bf0(cx, &mut relative) > 0.0 {
        let closing = relative[2] * to[2] + relative[1] * to[1] + relative[0] * to[0];
        if closing > s20 {
            s20 = closing;
        }
    }
    let s1b = !(reference != NONE && (l2::prop_ref(cx.ai, reference).o27() as i8) < 1);

    let (zero, one, half) = (0.0f32, f32::from_bits(0x3f80_0000), f32::from_bits(0x3f00_0000));
    let (cone, three_and_half, two_and_half) =
        (f32::from_bits(0x3f5d_b3d7), f32::from_bits(0x4060_0000), f32::from_bits(0x4020_0000));
    let mut xmm1 = zero;
    let mut xmm2 = zero;
    let mut go;
    if f32::from_bits(0x4170_0000) > len {
        if s1b {
            let mut s14 = zero;
            let dot = to[2] * forward[2] + to[1] * forward[1] + to[0] * forward[0];
            xmm1 = dot;
            if dot > cone {
                xmm2 = (dot - cone) * f32::from_bits(0x40ee_d9ea);
            } else {
                if one > len {
                    s14 = one;
                }
                xmm2 = s14;
            }
            go = if s13 {
                Goto::Distance
            } else if len > three_and_half && half > s20 {
                Goto::Count
            } else {
                Goto::Score
            };
        } else if s13 {
            go = Goto::Distance;
        } else {
            go = Goto::Lost;
        }
    } else {
        go = Goto::Lost;
    }
    if go == Goto::Lost {
        xmm1 = zero;
        go = Goto::Count;
    }
    if go == Goto::Distance {
        if two_and_half > len {
            xmm2 += one;
        } else if !(len > three_and_half) {
            let mut over = len - two_and_half;
            if zero > over {
                over = zero;
            }
            xmm2 += one - over;
        }
        if s20 > half {
            xmm2 += one;
        }
        go = Goto::Score;
    }
    if go == Goto::Score {
        go = if xmm2 > zero {
            // 267013: the lock goes to this player's slot.
            let lock = cx.actor(actor).o31c();
            if lock == -1 {
                let a = cx.actor_mut(actor);
                a.set_o31e(0);
                a.set_o320(0);
            } else if lock as u16 == lo {
                let a = cx.actor_mut(actor);
                let w = a.o320();
                if w > 0 {
                    a.set_o320(w.wrapping_sub(2));
                }
            } else {
                return;
            }
            cx.actor_mut(actor).set_o31c(lo as i16);
            Goto::Faced
        } else {
            Goto::Count
        };
    }
    if go == Goto::Count {
        if cx.actor(actor).o31c() != lo as i16 {
            return;
        }
        let a = cx.actor_mut(actor);
        a.set_o320(a.o320().wrapping_add(1));
        if zero > s20 {
            a.set_o320(a.o320().wrapping_add(1));
        }
        let limit = l2::ticks(cx, f32::from_bits(0x4080_0000));
        let a = cx.actor(actor);
        if i32::from(a.o320()) > limit || a.o31e() < ticks2 as i16 {
            keep = false;
        }
        // 2670d6: `jne 26710d` past the count of faced ticks (the lock is on this slot, so it falls through).
        if a.o31c() != lo as i16 {
            if !keep {
                lose(cx, actor, lo);
            }
            return;
        }
    }
    // 2670df
    let a = cx.actor_mut(actor);
    a.set_o31e(a.o31e().wrapping_add(1));
    if xmm1 > cone && two_and_half > len {
        let a = cx.actor_mut(actor);
        a.set_o31e(a.o31e().wrapping_add(1));
    }
    if !keep {
        lose(cx, actor, lo);
    }
}

/// `267115`: the actor's lock is let go when it is on the player whose slot word is `lo`.
fn lose(cx: &mut AiCx, actor: Handle, lo: u16) {
    if cx.actor(actor).o31c() == lo as i16 {
        let a = cx.actor_mut(actor);
        a.set_o31c(-1);
        a.set_o31e(0);
        a.set_o320(0);
    }
}
