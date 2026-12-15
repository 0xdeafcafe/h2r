//! Clump upkeep (lane 16): `2683f0` to `269da0`, the passes that keep clumps (`[0x502420]`) alive:
//! the weekly census of who belongs to which clump (`2689d0`), the centre (`268900`), the props
//! (`268700`, `269870`), a clump taking in another (`269580`) and the free of one (`2691b0`).
//!
//! Records are passed as their handles, as the plan page lays the wrappers out; the retail passes the
//! record's address, which names the same slot. The object marks are the guest's: the stamp
//! `[0x4de2fc]`, the flag byte `[0x4de2f8]` and the table at `0x4de300`, one dword an object slot.

use sim_objects::marks::{self, Marks};
use sim_world::Handle;

use crate::actors::{self, ActorIter};
use crate::cx::AiCx;
use crate::entry::{Entry, Port};
use crate::fx::{self, Fx};
use crate::l2::{self, Obs, NONE};
use crate::perception;
use crate::records::Clump;
use crate::x;

use super::next_clump;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x2683f0, "clumps::upkeep::f2683f0"),
    (0x2684f0, "clumps::upkeep::f2684f0"),
    (0x268700, "clumps::upkeep::f268700"),
    (0x2687a0, "clumps::upkeep::f2687a0"),
    (0x268810, "clumps::upkeep::f268810"),
    (0x268840, "clumps::upkeep::f268840"),
    (0x268900, "clumps::upkeep::f268900"),
    (0x2689d0, "clumps::upkeep::f2689d0"),
    (0x268bb0, "clumps::upkeep::f268bb0"),
    (0x268c60, "clumps::upkeep::f268c60"),
    (0x268c90, "clumps::upkeep::f268c90"),
    (0x269040, "clumps::upkeep::f269040"),
    (0x2691b0, "clumps::upkeep::f2691b0"),
    (0x269250, "clumps::upkeep::f269250"),
    (0x2694d0, "clumps::upkeep::f2694d0"),
    (0x269580, "clumps::upkeep::f269580"),
    (0x269870, "clumps::upkeep::f269870"),
    (0x269da0, "clumps::upkeep::f269da0"),
];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[];

/// The mark stamp and the flag byte the object code reads while a marking pass runs; the mark table is the
/// installed object marks (`sim_objects::marks`, retail's `0x4de300`).
const STAMP: u32 = Marks::RETAIL.generation;
const FLAG: u32 = Marks::RETAIL.active;

/// Starts a marking pass: the stamp takes one more and the flag is set; the stamp.
pub(crate) fn begin_marks(cx: &mut AiCx<'_>) -> u32 {
    let stamp = cx.mem_u32(STAMP).wrapping_add(1);
    cx.set_mem_u32(STAMP, stamp);
    cx.mem_write(FLAG, &[1]);
    stamp
}

/// Ends the marking pass.
pub(crate) fn end_marks(cx: &mut AiCx<'_>) {
    cx.mem_write(FLAG, &[0]);
}

/// Marks the object slot `object` names with `stamp`, written only when it differs; whether it was not marked.
/// A slot past the marks counts as marked, with a gap.
pub(crate) fn mark(cx: &mut AiCx<'_>, object: u32, stamp: u32) -> bool {
    let Some(at) = marks::at_or_gap(&marks::current(), object, "ai clump marks") else {
        return false;
    };
    if cx.mem_u32(at) == stamp {
        return false;
    }
    cx.set_mem_u32(at, stamp);
    true
}

/// Whether the object handle names a live object: its header's salt is the handle's.
fn object_live(cx: &AiCx<'_>, raw: u32) -> bool {
    raw != NONE && cx.objects.get(Handle::from_raw(raw)).is_some()
}

/// Whether the prop handle names a live prop (index under the high water mark, the salt the handle's).
fn prop_live(cx: &AiCx<'_>, raw: u32) -> bool {
    raw != NONE && cx.ai.props.get(Handle::from_raw(raw)).is_some()
}

/// The swarm's objects, each marked with `stamp` (the swarm's own object slot is not): the chain starts at the
/// swarm's first object, and a member's next is the dword at `+0xc` of the block its word `+0x13a` points at,
/// none when its dword `+0x134` is set.
fn mark_swarm_members(cx: &mut AiCx<'_>, swarm: u32, stamp: u32) {
    let Some(sh) = cx.ai.swarms.handle_at(swarm as u16) else {
        panic!("sim-ai: swarm slot {:#x} is free", swarm & 0xffff);
    };
    let mut member = cx.ai.swarms.get(sh).expect("live").object();
    while member != NONE {
        let next = if l2::body_u32(cx, member, 0x134) == 0 {
            let off = i32::from(l2::body_u16(cx, member, 0x13a) as i16);
            l2::body_u32(cx, member, (off + 0xc) as u32)
        } else {
            NONE
        };
        mark(cx, member, stamp);
        member = next;
    }
}

/// The words at `0x44ae58`: 0 is no rate, 1 to 3 the three block floats, 4 one.
const RATES: [i16; 16] = [0, 0, 1, 3, 0, 1, 2, 3, 0, 2, 3, 4, 0, 3, 4, 4];

/// `2683f0`'s word `index` of the table at `0x44ae58`; past the table's 16 words, the word retail reads there.
fn rate_word(cx: &mut AiCx, index: i32) -> i16 {
    match usize::try_from(index).ok().and_then(|i| RATES.get(i)) {
        Some(&r) => r,
        None => cx.mem_i16(0x0044_ae58u32.wrapping_add((index * 2) as u32)),
    }
}

/// `2683f0` (`eax` a prop reference, `ebx` an actor, stack 0 a word): how fast the actor lets the reference's
/// observation pass (`xmm0`). Zero for an actor with no perception block and for a reference of a kind outside
/// 1 to 8; one for kinds 2 to 4 and 8, for kind 1 whose observation has a time, and where the actor's level
/// table says so; for the rest the tick's seconds over the actor's block float `+0x24`, `+0x28` or `+0x2c` that
/// is above zero. The level is `263d30`'s (0 to 2) and the table `0x44ae58` is read by `mode + level * 4`.
pub async fn f2683f0(cx: &mut AiCx<'_>, reference: u32, actor: Handle, mode: i16) -> f32 {
    let block = x::ai::f1e51a0_block(cx, actor).await;
    if block == 0 {
        return 0.0;
    }
    let kind = i32::from(l2::prop_ref(cx.ai, reference).o18()) - 1;
    match kind {
        0 => {
            let obs = perception::f25d690(cx, reference);
            if l2::rd32(obs.bytes(cx.ai), 0x3c) != NONE {
                return 1.0;
            }
        }
        4..=6 => {}
        _ => return if (1..=3).contains(&kind) || kind == 7 { 1.0 } else { 0.0 },
    }
    let level = x::ai::f263d30(cx, actor).await;
    let index = i32::from(mode) + i32::from(level) * 4;
    let rate = rate_word(cx, index);
    let at = match rate {
        0 => return 0.0,
        1 => 0x24,
        2 => 0x28,
        3 => 0x2c,
        _ => return 1.0,
    };
    let value = f32::from_bits(cx.mem_u32(block + at));
    if value > 0.0 {
        cx.tick.dt / value
    } else {
        1.0
    }
}

/// `2684f0` (`eax` an actor): the first word of the block of the track of the actor's reference `+0x338`
/// (`ax`); zero when it has none.
pub fn f2684f0(cx: &AiCx<'_>, actor: Handle) -> i16 {
    let reference = cx.actor(actor).o338();
    if reference == NONE {
        return 0;
    }
    match perception::f25d700(cx, reference) {
        Some(track) => l2::rd16(l2::track_block(l2::track(cx.ai, track)), 0) as i16,
        None => 0,
    }
}

/// `268700` (`eax` a clump): every prop of the clump whose object is gone is taken out (`26aaf0`).
pub async fn f268700(cx: &mut AiCx<'_>, clump: u32) {
    let mut prop = l2::clump(cx.ai, clump).first_prop();
    while prop != NONE {
        let (object, next) = {
            let p = l2::prop(cx.ai, prop);
            (p.object(), p.next())
        };
        if !object_live(cx, object) {
            x::ai::f26aaf0(cx, clump, prop).await;
        }
        prop = next;
    }
}

/// `2687a0` (`eax` a clump): an active clump takes the tick as `+0x20` when one of its actors is active; with none it
/// goes inactive and takes the tick before.
pub fn f2687a0(cx: &mut AiCx<'_>, clump: u32) {
    if l2::clump(cx.ai, clump).active() == 0 {
        return;
    }
    let tick = cx.tick.tick;
    let mut actor = l2::clump(cx.ai, clump).first_actor();
    while actor != NONE {
        let (active, next) = {
            let a = cx.actor(Handle::from_raw(actor));
            (a.active(), a.next_in_clump())
        };
        if active != 0 {
            l2::clump_mut(cx.ai, clump).set_o20(tick);
            return;
        }
        actor = next;
    }
    let c = l2::clump_mut(cx.ai, clump);
    c.set_active(0);
    c.set_o20(tick.wrapping_sub(1));
}

/// `268810` (`eax` a clump): the clump is active again, with the least score of a prop 1.
pub fn f268810(cx: &mut AiCx<'_>, clump: u32) {
    let c = l2::clump_mut(cx.ai, clump);
    c.set_active(1);
    c.set_o24(1);
}

/// `268840` (no arguments): each active clump is brought up to date (`2687a0`) and has its centre made
/// (`268900`); then the actors are sorted into clumps (`2689d0`) and the clumps looked after (`268c90`).
pub async fn f268840(cx: &mut AiCx<'_>) {
    let mut last = -1;
    while cx.ai.globals.enabled() != 0 {
        let Some(h) = next_clump(cx, last) else { break };
        last = i32::from(h.index());
        if l2::clump(cx.ai, h.raw()).active() != 0 {
            f2687a0(cx, h.raw());
            f268900(cx, h.raw());
        }
    }
    f2689d0(cx).await;
    f268c90(cx).await;
}

/// `268900` (`eax` a clump): the clump's centre is the mean of its actors' positions (`+0x238`) and its count their
/// number; the mean is the reciprocal of the count times each sum, on the x87 stack, so with its precision.
pub fn f268900(cx: &mut AiCx<'_>, clump: u32) {
    let mut sum = [0.0f32; 3];
    let mut count: i16 = 0;
    let mut actor = l2::clump(cx.ai, clump).first_actor();
    while actor != NONE {
        let (p, next) = {
            let a = cx.actor(Handle::from_raw(actor));
            (a.o238(), a.next_in_clump())
        };
        for i in 0..3 {
            sum[i] += p[i];
        }
        count = count.wrapping_add(1);
        actor = next;
    }
    {
        let c = l2::clump_mut(cx.ai, clump);
        c.set_centre([0.0; 3]);
        c.set_count(count);
    }
    if count <= 0 {
        return;
    }
    let mut x = Fx::new();
    x.fild(i32::from(count));
    x.fld1();
    x.fdivrp(1);
    x.fld_st(0);
    x.fmul(sum[0]);
    let a = x.fstp();
    x.fld_st(0);
    x.fmul(sum[1]);
    let b = x.fstp();
    x.fmul(sum[2]);
    let c = x.fstp();
    l2::clump_mut(cx.ai, clump).set_centre([a, b, c]);
}

/// `2689d0` (no arguments): each active actor goes to the clump of its team with the best weight (`268bb0`, above
/// nothing); one with none makes a clump (`269040`); the actor moves out of its old clump (`269580` takes the old
/// clump's props into the new, `2694d0` lets the actor go) and into the new (`269250`).
pub async fn f2689d0(cx: &mut AiCx<'_>) {
    let mut it = ActorIter::new(true);
    let mut next = actors::f1e46c0(cx, &mut it);
    while let Some(actor) = next {
        let team = cx.actor(actor).team();
        let mut best = NONE;
        let mut best_weight = 0.0f32;
        if cx.ai.globals.enabled() != 0 {
            let mut last = -1;
            while let Some(h) = next_clump(cx, last) {
                last = i32::from(h.index());
                if l2::clump(cx.ai, h.raw()).team() != team {
                    continue;
                }
                let weight = f268bb0(cx, h.raw(), actor);
                if weight > best_weight {
                    best = h.raw();
                    best_weight = weight;
                }
            }
        }
        if best != NONE {
            let current = cx.actor(actor).clump();
            if best != current {
                if current != NONE {
                    f269580(cx, best, current).await;
                    let again = cx.actor(actor).clump();
                    f2694d0(cx, again, actor).await;
                }
                f269250(cx, best, actor).await;
            }
        } else {
            let position = cx.actor(actor).o238();
            let new = f269040(cx, position, team as u16).await;
            if new != NONE {
                let current = cx.actor(actor).clump();
                if current != NONE {
                    l2::clump_mut(cx.ai, new).set_centre(position);
                    f269580(cx, new, current).await;
                    let again = cx.actor(actor).clump();
                    f2694d0(cx, again, actor).await;
                }
                f269250(cx, new, actor).await;
            }
        }
        next = actors::f1e46c0(cx, &mut it);
    }
}

/// `268bb0` (`eax` a clump's record, `ecx` an actor): the weight of the actor to the clump, on the x87 stack: the
/// distance from the clump's centre to the actor; none (0) past 6, one (1) inside 4, else the clump's count times 10
/// over the distance as a word, but no more than one.
pub fn f268bb0(cx: &AiCx<'_>, clump: u32, actor: Handle) -> f32 {
    let (centre, count) = {
        let c = l2::clump(cx.ai, clump);
        (c.centre(), c.count())
    };
    let p = cx.actor(actor).o238();
    let mut x = Fx::new();
    x.fld(centre[0]);
    x.fsub(p[0]);
    x.fld(centre[1]);
    x.fsub(p[1]);
    x.fld(centre[2]);
    x.fsub(p[2]);
    x.fld_st(2);
    x.fmulp(3);
    x.fld_st(1);
    x.mul_st(2);
    x.faddp(3);
    x.fld_st(0);
    x.mul_st(1);
    x.faddp(3);
    x.fxch(2);
    x.fsqrt();
    x.fstp_st(2);
    x.fstp_st(0);
    let dist = x.fst();
    x.fld64(6.0);
    x.fxch(1);
    let flags = x.fcomip(1);
    x.fstp_st(0);
    if !fx::jbe(flags) {
        return 0.0;
    }
    x.fld(dist);
    x.fld64(4.0);
    let flags = x.fcomip(1);
    x.fstp_st(0);
    if !fx::jbe(flags) {
        return 1.0;
    }
    x.fild(i32::from(count));
    x.fmul64(10.0);
    x.fdiv(dist);
    let v = i32::from(x.ftol() as i16);
    x.fild(v);
    x.fld64(1.0);
    x.fld_st(1);
    let flags = x.fcomip(1);
    x.fstp_st(0);
    if fx::jbe(flags) {
        x.fstp()
    } else {
        x.fstp_st(0);
        1.0
    }
}

/// `268c60` (`eax` a clump): the clump's `+0x38` is the tick.
pub fn f268c60(cx: &mut AiCx<'_>, clump: u32) {
    let tick = cx.tick.tick;
    l2::clump_mut(cx.ai, clump).set_o38(tick);
}

/// Whether a player's unit is within 15 of the actor, or (otherwise) whether a player can see the actor's unit.
async fn actor_seen(cx: &mut AiCx<'_>, actor: Handle) -> bool {
    let (pos, unit) = {
        let a = cx.actor(actor);
        (a.o238(), a.unit())
    };
    let high_water = cx.players.players.high_water() as i32;
    for i in 0..high_water {
        let Some(player) = cx.players.players.handle_at(i as u16) else { continue };
        let theirs = cx.players.players.get(player).expect("live").unit();
        if theirs == NONE {
            continue;
        }
        let at = x::obj::fb9dd0(cx, theirs).await;
        let dz = at[2] - pos[2];
        let dy = at[1] - pos[1];
        let dx = at[0] - pos[0];
        let d2 = dz * dz + dy * dy + dx * dx;
        if 225.0 > d2 {
            return true;
        }
    }
    unit != NONE && x::obj::fbba80(cx, unit).await
}

/// `268c90`'s turn for one actor that nobody is near: its unit (or its swarm) is let go and its target is released.
async fn release_actor(cx: &mut AiCx<'_>, actor: Handle) {
    let (target, unit, other) = {
        let a = cx.actor(actor);
        (a.o26c(), a.unit(), a.other())
    };
    let target = if target != NONE && target != unit { target } else { NONE };
    actors::f1e2a90(cx, actor).await;
    if unit != NONE {
        x::obj::fb83b0(cx, unit, 1).await;
        x::obj::fb8460(cx, unit, 1).await;
    } else if other != NONE {
        crate::swarms::f28e200(cx, Handle::from_raw(other)).await;
    }
    if target == NONE || !object_live(cx, target) {
        return;
    }
    let mut walk = x::unit::fd0620(cx, target).await;
    let mut more = x::unit::fd0690(cx, &mut walk).await;
    while more {
        if l2::body_u8(cx, walk[4], 0xaa) == 0 {
            return;
        }
        more = x::unit::fd0690(cx, &mut walk).await;
    }
    x::obj::fb8540(cx, Handle::from_raw(target)).await;
}

/// `268c90` (no arguments): a clump that was told of an actor near a player (`+0x3c`) and has not been told for ten
/// seconds has its actors looked at: one with a unit or swarm no player is near is let go (`1e2a90`, the unit or
/// swarm, the target), one that is near keeps the flag. A clump left with no actors is freed (`2691b0`).
pub async fn f268c90(cx: &mut AiCx<'_>) {
    let mut last = -1;
    while cx.ai.globals.enabled() != 0 {
        let Some(h) = next_clump(cx, last) else { break };
        last = i32::from(h.index());
        let raw = h.raw();
        let (told, since) = {
            let c = l2::clump(cx.ai, raw);
            (c.o3c(), c.o38())
        };
        let due = since == NONE || (since as i32).wrapping_add(l2::ticks(cx, 10.0)) < cx.tick.tick as i32;
        if told != 0 && due {
            let mut actor = l2::clump(cx.ai, raw).first_actor();
            l2::clump_mut(cx.ai, raw).set_o3c(0);
            while actor != NONE {
                let ah = Handle::from_raw(actor);
                let (next, oc, active) = {
                    let a = cx.actor(ah);
                    (a.next_in_clump(), a.oc(), a.active())
                };
                actor = next;
                if oc == 0 {
                    continue;
                }
                if active != 0 && actor_seen(cx, ah).await {
                    l2::clump_mut(cx.ai, raw).set_o3c(1);
                    continue;
                }
                release_actor(cx, ah).await;
            }
        }
        if l2::clump(cx.ai, raw).count() == 0 {
            f2691b0(cx, raw).await;
        }
    }
}

/// `269040` (stack 0 a pointer to a position, stack 1 a team word): a new clump at the position, its handle. A full
/// array gives up the clump that has gone longest without an active actor (`+0x20`) when the AI is enabled; none when
/// there is nothing to give up.
pub async fn f269040(cx: &mut AiCx<'_>, position: [f32; 3], team: u16) -> u32 {
    let mut made = cx.ai.clumps.alloc(Clump::default());
    if made.is_none() && cx.ai.globals.enabled() != 0 {
        let mut oldest = i32::MAX;
        let mut best = NONE;
        let mut last = -1;
        while let Some(h) = next_clump(cx, last) {
            last = i32::from(h.index());
            let since = l2::clump(cx.ai, h.raw()).o20() as i32;
            if since < oldest {
                oldest = since;
                best = h.raw();
            }
        }
        if best == NONE {
            return NONE;
        }
        f2691b0(cx, best).await;
        made = cx.ai.clumps.alloc(Clump::default());
    }
    let Some(h) = made else { return NONE };
    let tick = cx.tick.tick;
    let c = l2::clump_mut(cx.ai, h.raw());
    c.set_centre(position);
    c.set_team(team as i16);
    c.set_count(0);
    c.set_first_actor(NONE);
    c.set_first_prop(NONE);
    c.set_active(1);
    c.set_o1e(0);
    c.set_o20(tick);
    c.set_o26(0);
    c.set_o28(tick);
    c.set_o30(0);
    c.set_o34(NONE);
    c.set_o38(NONE);
    c.set_o3c(0);
    c.set_o2c(50.0);
    c.set_o24(1);
    c.set_actors(0);
    c.set_o4c(NONE);
    h.raw()
}

/// `2691b0` (stack 0 a clump's record): every prop is taken out (`26aaf0`), every actor let go (`2694d0`) and the
/// clump freed.
pub async fn f2691b0(cx: &mut AiCx<'_>, clump: u32) {
    let mut prop = l2::clump(cx.ai, clump).first_prop();
    while prop != NONE {
        let next = l2::prop(cx.ai, prop).next();
        x::ai::f26aaf0(cx, clump, prop).await;
        prop = next;
    }
    let mut actor = l2::clump(cx.ai, clump).first_actor();
    while actor != NONE {
        let ah = Handle::from_raw(actor);
        let next = cx.actor(ah).next_in_clump();
        f2694d0(cx, clump, ah).await;
        actor = next;
    }
    let h = l2::handle(&cx.ai.clumps, clump, "clump");
    let _ = cx.ai.clumps.free(h);
}

/// `269250` (stack 0 a clump's record, stack 1 an actor): the actor joins the clump at the head of its list. The
/// actor's prop references are shared with the clump's props (`26b1d0`): each reference moves to the clump's prop for
/// its object (`26b120`), or, with none, is taken off the actor and freed with its track; then each prop of the
/// clump that no reference of the actor covers gets a reference of the actor's (`26a8d0`, `26aa40`).
pub async fn f269250(cx: &mut AiCx<'_>, clump: u32, actor: Handle) {
    {
        let c = l2::clump_mut(cx.ai, clump);
        let n = c.count();
        c.set_count(n.wrapping_add(1));
    }
    x::ai::f26b1d0(cx, actor).await;
    let head = l2::clump(cx.ai, clump).first_actor();
    {
        let a = cx.actor_mut(actor);
        a.set_clump(clump);
        a.set_next_in_clump(head);
    }
    l2::clump_mut(cx.ai, clump).set_first_actor(actor.raw());
    let (active, oc) = {
        let a = cx.actor(actor);
        (a.active(), a.oc())
    };
    if active != 0 && l2::clump(cx.ai, clump).active() == 0 {
        let c = l2::clump_mut(cx.ai, clump);
        c.set_active(1);
        c.set_o24(1);
    }
    if oc != 0 {
        l2::clump_mut(cx.ai, clump).set_o3c(1);
    }
    let stamp = begin_marks(cx);
    let mut reference = cx.actor(actor).prop_refs();
    while reference != NONE {
        let (next, object) = {
            let r = l2::prop_ref(cx.ai, reference);
            (r.next(), r.object())
        };
        mark(cx, object, stamp);
        let prop = x::ai::f26b120(cx, clump, object).await;
        if prop == NONE {
            x::ai::f26abd0(cx, reference).await;
            let track = l2::prop_ref(cx.ai, reference).track();
            if track != NONE {
                let th = l2::handle(&cx.ai.tracks, track, "track");
                let _ = cx.ai.tracks.free(th);
            }
            let rh = l2::handle(&cx.ai.prop_refs, reference, "prop reference");
            let _ = cx.ai.prop_refs.free(rh);
        } else {
            link_reference(cx, prop, reference);
        }
        reference = next;
    }
    let mut prop = l2::clump(cx.ai, clump).first_prop();
    while prop != NONE {
        let (next, object) = {
            let p = l2::prop(cx.ai, prop);
            (p.next(), p.object())
        };
        if mark(cx, object, stamp) {
            let r = x::ai::f26a8d0(cx, prop).await;
            if r != NONE {
                link_reference(cx, prop, r);
                x::ai::f26aa40(cx, actor, r).await;
            }
        }
        prop = next;
    }
    end_marks(cx);
}

/// Puts the prop reference at the head of the prop's references.
fn link_reference(cx: &mut AiCx<'_>, prop: u32, reference: u32) {
    let old = l2::prop(cx.ai, prop).first_ref();
    if old != NONE {
        l2::prop_ref_mut(cx.ai, old).set_prev_of_prop(reference);
    }
    {
        let r = l2::prop_ref_mut(cx.ai, reference);
        r.set_next_of_prop(old);
        r.set_prop(prop);
    }
    l2::prop_mut(cx.ai, prop).set_first_ref(reference);
}

/// `2694d0` (`eax` a clump's record, `edx` an actor): the actor is taken out of the clump's list, wherever it stands
/// (found by its whole handle; none found leaves the clump as it is), its references are let go of their props
/// (`26ac60`) and the clump's count takes one off.
pub async fn f2694d0(cx: &mut AiCx<'_>, clump: u32, actor: Handle) {
    let mut before: Option<Handle> = None;
    let mut at = l2::clump(cx.ai, clump).first_actor();
    if at == NONE {
        return;
    }
    while at != actor.raw() {
        let ah = Handle::from_raw(at);
        let next = cx.actor(ah).next_in_clump();
        if next == NONE {
            return;
        }
        before = Some(ah);
        at = next;
    }
    let next = cx.actor(actor).next_in_clump();
    match before {
        None => l2::clump_mut(cx.ai, clump).set_first_actor(next),
        Some(b) => cx.actor_mut(b).set_next_in_clump(next),
    }
    cx.actor_mut(actor).set_clump(NONE);
    let mut reference = cx.actor(actor).prop_refs();
    while reference != NONE {
        let next = l2::prop_ref(cx.ai, reference).next();
        x::ai::f26ac60(cx, reference).await;
        reference = next;
    }
    let c = l2::clump_mut(cx.ai, clump);
    let n = c.count();
    c.set_count(n.wrapping_sub(1));
}

/// `269580` (`eax` the clump that takes in, `ecx` the clump taken from): each prop of the taker is marked by its object
/// (a swarm object by the swarm's objects, not its own); each prop of the other whose object is of any type (`badc0`)
/// and not yet marked is copied to the taker (`26a860`, `26a960`). The taker then takes the larger range
/// `+0x2c`, the union of the flags `+0x30`, the larger tick `+0x34` and the larger score `+0x26` with its tick.
pub async fn f269580(cx: &mut AiCx<'_>, dest: u32, src: u32) {
    let stamp = begin_marks(cx);
    let mut prop = l2::clump(cx.ai, dest).first_prop();
    while prop != NONE {
        let (next, object) = {
            let p = l2::prop(cx.ai, prop);
            (p.next(), p.object())
        };
        prop = next;
        if !object_live(cx, object) {
            continue;
        }
        if l2::body_u8(cx, object, 0xaa) == 0x0c && l2::body_u32(cx, object, 0x134) == 0 {
            let off = i32::from(l2::body_u16(cx, object, 0x13a) as i16);
            let swarm = l2::body_u32(cx, object, (off + 8) as u32);
            if swarm != NONE {
                mark_swarm_members(cx, swarm, stamp);
                continue;
            }
        }
        mark(cx, object, stamp);
    }
    let mut props = Vec::new();
    let mut prop = l2::clump(cx.ai, src).first_prop();
    while prop != NONE {
        props.push(prop);
        prop = l2::prop(cx.ai, prop).next();
    }
    for prop in props {
        if !prop_live(cx, prop) {
            continue;
        }
        let object = l2::prop(cx.ai, prop).object();
        if !x::obj::fbadc0(cx, Handle::from_raw(object), u32::MAX).await {
            continue;
        }
        if !mark(cx, object, stamp) {
            continue;
        }
        let copy = x::ai::f26a860(cx, prop, dest).await;
        if copy != NONE {
            x::ai::f26a960(cx, dest, copy).await;
        }
    }
    end_marks(cx);
    let (range, flags, tick, score, score_tick) = {
        let s = l2::clump(cx.ai, src);
        (s.o2c(), s.o30(), s.o34(), s.o26(), s.o28())
    };
    let d = l2::clump_mut(cx.ai, dest);
    if range > d.o2c() {
        d.set_o2c(range);
    }
    d.set_o30(d.o30() | flags);
    if (tick as i32) > d.o34() as i32 {
        d.set_o34(tick);
    }
    if score > d.o26() {
        d.set_o26(score);
        d.set_o28(score_tick);
    }
}

/// `269da0` (stack 0 and 1 two candidates): the order of the candidates `269870` sorts: the larger score word
/// (`+8`) first; of equal scores the one with a prop (`+0xc`) after one with none.
pub fn f269da0(a: &[u32; 4], b: &[u32; 4]) -> i32 {
    let (x, y) = (a[2] as u16 as i16, b[2] as u16 as i16);
    if x > y {
        -1
    } else if x < y || a[3] == NONE {
        1
    } else if b[3] == NONE {
        -1
    } else {
        1
    }
}

/// `269870`'s budget of props one clump keeps (`269d21`: `cmp word [esp+0x14], 0x32`). The word at `esp+0x14` counts
/// the props this call made (`269c26`, after `26a4f0`) or kept (`269d0e`) for this one clump, so it is no count of an
/// array: neither the clump array (`Limits::clumps`, also 20) nor the props array (256) bounds it. It is a tuning value
/// and stays retail's whatever the limits.
const CLUMP_PROPS: i16 = 0x32;

/// `269870`'s budget of props kept for low-score candidates (score under 3): `269bcb`, `cmp word [esp+0x14], 0x14`,
/// the same per-clump counter as [`CLUMP_PROPS`], so not `Limits::clumps` though both are 20.
const CLUMP_PROPS_LOW_SCORE: i16 = 0x14;

/// `269870` (`eax` a clump): the clump's props are brought up to date. The range is the largest perception range of
/// its actors (at least 50); the clusters the actors stand in and those they reach are the cluster mask; the actors'
/// objects are marked and the clump's props scored (`269e60`), dropped (`26aaf0`) when under the clump's least score;
/// each object of the type mask in a masked cluster adds its candidate (`269de0`); the candidates, sorted (`269da0`),
/// are given props: a candidate without one gets a new prop (`26a4f0`, `26a310`, `26a960`), one with one the score
/// and, when its kind changes, the observation of the new kind; at most `CLUMP_PROPS` are kept, the rest (and the
/// low scores after `CLUMP_PROPS_LOW_SCORE`) dropped.
pub async fn f269870(cx: &mut AiCx<'_>, clump: u32) {
    let mut range = 50.0f32;
    let mut actor = l2::clump(cx.ai, clump).first_actor();
    while actor != NONE {
        let ah = Handle::from_raw(actor);
        let next = cx.actor(ah).next_in_clump();
        let block = x::ai::f1e51a0_block(cx, ah).await;
        if block != 0 {
            let r = f32::from_bits(cx.mem_u32(block + 4));
            if r > range {
                range = r;
            }
        }
        actor = next;
    }
    l2::clump_mut(cx.ai, clump).set_o2c(range);
    let tags = cx.tags;
    let sound = tags.l2.bsp_sound(0x269870);
    let clusters = sound.clusters;
    let words = ((i64::from(clusters) + 31) >> 5).max(0) as usize;
    let mut bits = vec![0u32; words];
    let mut none = [0u8; 2];
    cx.mem_read(0x4686c4, &mut none);
    let none = i16::from_le_bytes(none);
    let mut actor = l2::clump(cx.ai, clump).first_actor();
    while actor != NONE {
        let ah = Handle::from_raw(actor);
        let (cluster, next) = {
            let a = cx.actor(ah);
            (a.o254(), a.next_in_clump())
        };
        if cluster >= 0 && i32::from(cluster) < clusters {
            let base = words * cluster as usize;
            for i in (0..words).rev() {
                bits[i] |= sound.rows.get(base + i).copied().unwrap_or_default();
            }
        } else {
            let a = cx.actor_mut(ah);
            a.set_o250(NONE);
            a.set_o254(-1);
            a.set_o256(none);
        }
        actor = next;
    }
    let stamp = begin_marks(cx);
    let mut actor = l2::clump(cx.ai, clump).first_actor();
    while actor != NONE {
        let ah = Handle::from_raw(actor);
        let (o7, unit, other, next) = {
            let a = cx.actor(ah);
            (a.o7(), a.unit(), a.other(), a.next_in_clump())
        };
        if o7 == 0 {
            mark(cx, unit, stamp);
        } else {
            mark_swarm_members(cx, other, stamp);
        }
        actor = next;
    }
    let mut entries = [[0u32; 4]; x::ai::CANDIDATES];
    let mut count: u32 = 0;
    let mut prop = l2::clump(cx.ai, clump).first_prop();
    while prop != NONE {
        let (object, next) = {
            let p = l2::prop(cx.ai, prop);
            (p.object(), p.next())
        };
        let slot = count as i16 as usize;
        if slot >= x::ai::CANDIDATES {
            logging::gap!((), "sim-ai gap: more than {} candidates in a clump's props (0x269870)", x::ai::CANDIDATES);
            break;
        }
        let score = x::ai::f269e60(cx, object, clump, prop, &mut entries[slot]).await;
        if score >= l2::clump(cx.ai, clump).o24() {
            count += 1;
        } else {
            x::ai::f26aaf0(cx, clump, prop).await;
        }
        prop = next;
    }
    let mut it = [0x1023u32, 0, NONE, 0x8686_8686];
    while x::obj::fbaeb0(cx, &mut it).await {
        let object = it[2];
        let cluster = i32::from(l2::body_u16(cx, object, 0x2c) as i16);
        let hit = match mask_word(&bits, &it, cluster >> 5) {
            Some(w) => w & (1 << (cluster & 31)) != 0,
            None => logging::gap!(false, "sim-ai gap: cluster {cluster} outside the cluster mask of {clusters} (0x269870)"),
        };
        if hit {
            x::ai::f269de0(cx, object, clump, &mut entries, &mut count).await;
        }
    }
    end_marks(cx);
    let n = count as i16;
    crt_qsort(&mut entries[..n.max(0) as usize], &|a, b| f269da0(a, b));
    let mut created: i16 = 0;
    let mut i: i16 = 0;
    loop {
        if i >= n {
            return;
        }
        let e = entries[i as usize];
        let score = e[2] as u16 as i16;
        if score < 3 && created >= CLUMP_PROPS_LOW_SCORE {
            break;
        }
        let kind = e[0] as u16 as i16;
        if e[3] == NONE {
            let made = x::ai::f26a4f0(cx, clump, u32::from(score as u16)).await;
            if made != NONE {
                x::ai::f26a310(cx, e[1], kind, clump, made, u32::from(score as u16)).await;
                x::ai::f26a960(cx, clump, made).await;
                created = created.wrapping_add(1);
            }
        } else if prop_live(cx, e[3]) {
            let p = e[3];
            l2::prop_mut(cx.ai, p).set_oc(score);
            if l2::prop(cx.ai, p).o2() != kind {
                change_kind(cx, p, kind).await;
            }
            created = created.wrapping_add(1);
        }
        i += 1;
        if created >= CLUMP_PROPS {
            break;
        }
    }
    for k in i.max(0)..n {
        let p = entries[k as usize][3];
        if p != NONE && prop_live(cx, p) {
            x::ai::f26aaf0(cx, clump, p).await;
        }
    }
}

/// `269870`'s change of a prop's kind: the kinds whose row word `+4` is 0 or 1 get the observation block of the new kind
/// (made afresh for 0, copied from the first reference of the prop that has gone past state 0 for 1) and the prop's
/// `+4` set to 1; the kind is then taken.
async fn change_kind(cx: &mut AiCx<'_>, prop: u32, kind: i16) {
    let row4 = l2::kind_row4(kind, 0x269870);
    let mut rebuild = false;
    let mut obs: Option<Obs> = None;
    match row4 {
        0 => rebuild = true,
        1 => {
            let mut r = l2::prop(cx.ai, prop).first_ref();
            while r != NONE {
                let rr = l2::prop_ref(cx.ai, r);
                if rr.o24() >= 1 {
                    break;
                }
                r = rr.next_of_prop();
            }
            if r != NONE {
                if l2::prop_ref(cx.ai, r).track() != NONE {
                    obs = Some(perception::f25d690(cx, r));
                }
                rebuild = true;
            }
        }
        _ => {}
    }
    if rebuild {
        l2::prop_mut(cx.ai, prop).set_o4(1);
        if let Some(o) = obs {
            let src: Vec<u8> = match o {
                Obs::Prop(q) => l2::prop(cx.ai, q).bytes[0x58..0x58 + 0x6c].to_vec(),
                Obs::Track(t) => l2::track(cx.ai, t).bytes[4..4 + 0x6c].to_vec(),
            };
            l2::prop_mut(cx.ai, prop).bytes[0x58..0x58 + 0x6c].copy_from_slice(&src);
        } else {
            let (object, mut block) = {
                let p = l2::prop(cx.ai, prop);
                let mut b = [0u32; 27];
                for (i, w) in b.iter_mut().enumerate() {
                    *w = l2::rd32(&p.bytes, 0x58 + i * 4);
                }
                (p.object(), b)
            };
            x::ai::f25ccd0(cx, &mut block, object).await;
            let p = l2::prop_mut(cx.ai, prop);
            for (i, w) in block.iter().enumerate() {
                l2::wr32(&mut p.bytes, 0x58 + i * 4, *w);
            }
        }
    }
    l2::prop_mut(cx.ai, prop).set_o2(kind);
}

/// The C runtime's `qsort` (`0x321460`: the median-of-three quicksort with an explicit stack, partitions of at most
/// 8 left to a selection sort that moves the largest to the end): the same comparisons and swaps, so the same
/// order where `cmp` ties. Not stable.
pub(crate) fn crt_qsort<T>(v: &mut [T], cmp: &dyn Fn(&T, &T) -> i32) {
    const CUTOFF: usize = 8;
    if v.len() < 2 {
        return;
    }
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let (mut lo, mut hi) = (0usize, v.len() - 1);
    loop {
        let size = hi - lo + 1;
        if size <= CUTOFF {
            short_sort(v, lo, hi, cmp);
        } else {
            let mut mid = lo + size / 2;
            if cmp(&v[lo], &v[mid]) > 0 {
                v.swap(lo, mid);
            }
            if cmp(&v[lo], &v[hi]) > 0 {
                v.swap(lo, hi);
            }
            if cmp(&v[mid], &v[hi]) > 0 {
                v.swap(mid, hi);
            }
            let mut loguy = lo;
            let mut higuy = hi as isize;
            loop {
                if mid > loguy {
                    loop {
                        loguy += 1;
                        if !(loguy < mid && cmp(&v[loguy], &v[mid]) <= 0) {
                            break;
                        }
                    }
                }
                if mid <= loguy {
                    loop {
                        loguy += 1;
                        if !(loguy <= hi && cmp(&v[loguy], &v[mid]) <= 0) {
                            break;
                        }
                    }
                }
                loop {
                    higuy -= 1;
                    if !(higuy > mid as isize && cmp(&v[higuy as usize], &v[mid]) > 0) {
                        break;
                    }
                }
                if higuy < loguy as isize {
                    break;
                }
                v.swap(loguy, higuy as usize);
                if mid as isize == higuy {
                    mid = loguy;
                }
            }
            higuy += 1;
            if (mid as isize) < higuy {
                loop {
                    higuy -= 1;
                    if !(higuy > mid as isize && cmp(&v[higuy as usize], &v[mid]) == 0) {
                        break;
                    }
                }
            }
            if mid as isize >= higuy {
                loop {
                    higuy -= 1;
                    if !(higuy > lo as isize && cmp(&v[higuy as usize], &v[mid]) == 0) {
                        break;
                    }
                }
            }
            if higuy - lo as isize >= hi as isize - loguy as isize {
                if (lo as isize) < higuy {
                    stack.push((lo, higuy as usize));
                }
                if loguy < hi {
                    lo = loguy;
                    continue;
                }
            } else {
                if loguy < hi {
                    stack.push((loguy, hi));
                }
                if (lo as isize) < higuy {
                    hi = higuy as usize;
                    continue;
                }
            }
        }
        match stack.pop() {
            Some((l, h)) => (lo, hi) = (l, h),
            None => return,
        }
    }
}

/// `qsort`'s selection sort over `lo..=hi`: the last largest swapped to the end, the end moved in.
fn short_sort<T>(v: &mut [T], lo: usize, mut hi: usize, cmp: &dyn Fn(&T, &T) -> i32) {
    while hi > lo {
        let mut max = lo;
        for p in lo + 1..=hi {
            if cmp(&v[p], &v[max]) > 0 {
                max = p;
            }
        }
        v.swap(max, hi);
        hi -= 1;
    }
}

/// The word `w` of the cluster mask as `269b56` tests it: `test [esp+eax*4+34h]`, no bounds. The mask
/// starts at `esp+0x34`, and the four words below it (`esp+0x24` to `0x30`) are the object
/// iterator `it` that `fbaeb0` walks, so a cluster of -1 to -128 (the object is in no cluster) reads the
/// iterator's words, the last one (`0x86868686` at the start) first. Beyond that it is other locals.
fn mask_word(bits: &[u32], it: &[u32; 4], w: i32) -> Option<u32> {
    match w {
        -4..=-1 => Some(it[(4 + w) as usize]),
        _ => usize::try_from(w).ok().and_then(|w| bits.get(w)).copied(),
    }
}

#[cfg(test)]
mod mask_tests {
    use super::mask_word;

    #[test]
    fn a_cluster_of_none_reads_the_iterators_last_word() {
        let it = [0x1023, 0, u32::MAX, 0x8686_8686];
        let w = mask_word(&[0b10], &it, -1 >> 5).expect("inside the iterator");
        assert_ne!(w & (1 << (-1i32 & 31)), 0);
        assert_eq!(mask_word(&[0b10], &it, 0), Some(0b10));
        assert_eq!(mask_word(&[0b10], &it, -5), None);
    }
}

#[cfg(test)]
mod tests;
