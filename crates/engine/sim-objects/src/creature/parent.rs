//! `119c10 (object: stack 0)`, the creature's contact with what it moves
//! through (read at `119c10..11a13a` with `h2 disasm`; called by `118700`
//! for a parented creature's timer step). In order:
//!
//! 1. The best-contact handle (frame `+14`) is none, and the root velocity
//!    `ba1d0` fills the vector at `+8`. The speed is its length (x87,
//!    `f32` stored); at or below `[45dbdc]` nothing more happens.
//! 2. Otherwise the radius is body `+3c` plus `[45dc68]`, the direction
//!    (`+48`) the velocity over the speed times the radius, and the
//!    spatial query `bb050` (lists 1, types 3, location body `+28`, center
//!    body `+30`) fills up to 16 handles at `+ec`.
//! 3. Each handle whose body bit 2 of `+10a` is clear, whose pair test
//!    `1df560` (`si` its body's word `+138`, `cx` this body's `+12e`)
//!    and ray `1696d0` (flags `0x1800038`, the out block at `+58`) pass,
//!    whose out block says 4 and whose object is of type 0, and whose
//!    distance is under the best (`[44aed4]` to begin with), becomes the
//!    best and its out block's fields are copied to `+1c..+44`.
//! 4. With a best: the definition's `+16c` (or `+174` when the best's body
//!    `+f0` is positive and `+174` is set) names a damage record, built in
//!    place (`d6660`, then `d66d0` and the copies to `+74..+90`) and
//!    applied (`d7b80`). The definition's `+bc` bit 4 (read only when the
//!    best's `+f0` is positive) ends it with the creature's timer end
//!    `d6bc0`.
//! 5. Else with `+bc` bit 5 the creature is placed along the negated
//!    normal (`11d180`, `b75a0`, `b93b0`) and its timer (body `+204`) set
//!    from the tick rate; otherwise its velocity is pushed along the
//!    normal (`b7740`, `1c4b00`) and, when it is still moving, woken
//!    (`b9b90`, `b7360`, `bba20`).
//!
//! The frame `P` is `0x12c` bytes under the callee's entry `esp` (the
//! caller's frame less the argument and the return address), so every
//! pointer the callees get is retail's. Offsets below are from `P`.
//! `xmm2` and `xmm3` hold zero where retail uses them as zero.

#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::{Crea, CreatureHost, NONE, TIMER_SCALE, at, fistp};
use guest_layout::points;

/// Bytes the frame takes under the call's `esp`, with the argument and the
/// return address.
pub const FRAME: u32 = 0x12c + 8;

/// `.rdata`: the speed above which the creature moves.
const MOVES: u32 = 0x0045_dbdc;
/// `.rdata`: added to body `+3c` for the query radius.
const RADIUS: u32 = 0x0045_dc68;
/// `.rdata`: the distance a contact must beat.
const NEAREST: u32 = 0x0044_aed4;
/// `.rdata`: the normal's push scale, and the lower bound on it.
const PUSH_SCALE: u32 = 0x0045_e384;
const PUSH_FLOOR: u32 = 0x0045_dd30;
/// The collision flags `1696d0` takes in `eax`.
pub const RAY_FLAGS: u32 = 0x0180_0038;
/// The spatial query's list set, type set and capacity.
pub const QUERY_LISTS: u32 = 1;
pub const QUERY_TYPES: u32 = 3;
pub const QUERY_CAPACITY: u32 = 0x10;

fn float<H: CreatureHost>(h: &H, addr: u32) -> f32 {
    f32::from_bits(h.read32(addr))
}

fn put_float<H: CreatureHost>(h: &mut H, addr: u32, v: f32) {
    h.write32(addr, v.to_bits());
}

fn sext(v: u16) -> u32 {
    i32::from(v as i16) as u32
}

/// `119c10`.
pub async fn parent_check<H: CreatureHost>(host: &mut H, object: u32) {
    // The callees' frames lie under this one.
    host.reserve(FRAME);
    check(host, object).await;
    host.reserve(0);
}

async fn check<H: CreatureHost>(h: &mut H, object: u32) {
    let p = h.frame().wrapping_sub(FRAME);
    let s = |k: u32| at(p, k);
    let body = h.body(object);
    h.write32(s(0x14), NONE);
    h.root_velocity(object, s(8)).await;

    // The speed: x87 at 53 bits, stored as `f32`.
    let (x, y, z) = (f64::from(float(h, s(8))), f64::from(float(h, s(0xc))), f64::from(float(h, s(0x10))));
    let speed = (((y * y) + (z * z)) + (x * x)).sqrt() as f32;
    h.write32(s(0x18), speed.to_bits());
    if !(speed > float(h, MOVES)) {
        return;
    }

    let radius = float(h, at(body, 0x3c)) + float(h, RADIUS);
    h.write32(s(0x1c), radius.to_bits());
    let t = radius / speed;
    let (vx, vy, vz) = (float(h, s(8)), float(h, s(0xc)), float(h, s(0x10)));
    put_float(h, s(0x48), t * vx);
    put_float(h, s(0x4c), vy * t);
    put_float(h, s(0x50), vz * t);
    h.write32(s(0x18), h.read32(NEAREST));
    let count = h.spatial_visit(at(body, 0x28), at(body, 0x30), radius.to_bits(), s(0xec)).await;
    h.write32(s(0x54), i32::from(count as i16) as u32);
    if i32::from(count as i16) <= 0 {
        return;
    }

    let mut i = 0u32;
    while (i as i32) < h.read32(s(0x54)) as i32 {
        let index = i;
        let hit = h.read32(s(0xec) + 4 * index);
        i += 1;
        let hit_body = h.body(hit);
        if (h.read8(at(hit_body, 0x10a)) >> 2) & 1 != 0 {
            continue;
        }
        // `si` and `cx` are the low halves of the objects array and the
        // data pointer, as the loop leaves them.
        let array = h.read32(points::OBJECTS.base);
        let data = h.read32(array.wrapping_add(guest_layout::datum::layout::DATA));
        let esi = (array & 0xffff_0000) | u32::from(h.read16(at(hit_body, 0x138)));
        let ecx = (data & 0xffff_0000) | u32::from(h.read16(at(body, 0x12e)));
        if h.pair_test(ecx, esi).await == 0 {
            continue;
        }
        h.write16(s(0x7c), 0xffff);
        if h.ray(hit, at(body, 0x30), s(0x48), s(0x58), index, esi).await == 0 {
            continue;
        }
        if h.read32(s(0x58)) != 4 {
            continue;
        }
        let id = h.read32(s(0x98));
        if h.kind(id) != 0 {
            continue;
        }
        let distance = float(h, s(0x5c));
        if !(float(h, s(0x18)) > distance) {
            continue;
        }
        h.write32(s(0x14), id);
        let (a, b, c) = (sext(h.read16(s(0x9c))), sext(h.read16(s(0xb2))), sext(h.read16(s(0x9e))));
        h.write32(s(0x30), a);
        h.write32(s(0x20), b);
        h.write32(s(0x1c), c);
        for (to, from) in [(0x3c, 0x60), (0x40, 0x64), (0x44, 0x68), (0x24, 0x80), (0x28, 0x84), (0x2c, 0x88), (0x34, 0x74), (0x38, 0x78)] {
            let v = h.read32(s(from));
            h.write32(s(to), v);
        }
        put_float(h, s(0x18), distance);
    }

    let best = h.read32(s(0x14));
    if best == NONE {
        return;
    }
    let definition = h.definition(body);
    let best_body = h.body(best);
    let mut link = h.read32(definition.addr_of(Crea::IMPACT_DAMAGE));
    let mut ends = false;
    if float(h, at(best_body, 0xf0)) > 0.0 {
        let alt = h.read32(definition.addr_of(Crea::IMPACT_SHIELD_DAMAGE));
        ends = (h.read32(definition.addr_of(Crea::CREA_FLAGS)) >> 4) & 1 != 0;
        if alt != NONE {
            link = alt;
        }
    }
    if link != NONE {
        // `d6660` builds the record at `+58`; its word `+7c` is none first.
        h.write16(s(0xd4), 0xffff);
        h.damage_record(s(0x58), link).await;
        h.damage_fill(object, s(0x60)).await;
        for (to, from) in [(0x74, 0x34), (0x78, 0x38), (0x7c, 0x3c), (0x80, 0x40), (0x84, 0x44)] {
            let v = h.read32(s(from));
            h.write32(s(to), v);
        }
        for (to, from) in [(0x88, 0x30), (0x8c, 0x34), (0x90, 0x38)] {
            let v = h.read32(at(body, from));
            h.write32(s(to), v);
        }
        let args = [s(0x58), h.read32(s(0x14)), h.read32(s(0x1c)), h.read32(s(0x30)), h.read32(s(0x20)), s(0x24)];
        // `119f5a` leaves the third and second stack arguments in eax
        // and ecx. The source object is still in esi from `119ed8`.
        h.child_apply(args[2], args[1], object, args).await;
    }

    if ends {
        h.timer_end(object).await;
        return;
    }
    if (h.read32(definition.addr_of(Crea::CREA_FLAGS)) >> 5) & 1 != 0 {
        // Along the negated normal.
        for (to, from) in [(8, 0x24), (0xc, 0x28), (0x10, 0x2c)] {
            let v = 0.0f32 - float(h, s(from));
            put_float(h, s(to), v);
        }
        h.orient(s(8), at(body, 0x7c), s(0xe0), s(0x48)).await;
        h.place(s(0x3c), s(8), s(0x48), object, s(0x34)).await;
        let (word, best) = (h.read32(s(0x1c)), h.read32(s(0x14)));
        h.b93b0(best, object, word).await;
        let time = h.read32(points::GAME_TIME.base);
        let rate = f32::from(h.read16(at(time, 2)) as i16) * float(h, TIMER_SCALE);
        put_float(h, s(0x30), rate);
        let ticks = fistp(rate);
        h.write32(s(0x20), ticks as u32);
        h.write8(at(body, 0x204), ticks as u8);
    } else {
        // Along the surface: the velocity is pushed and the creature woken.
        let (vx, vy, vz) = (float(h, s(8)), float(h, s(0xc)), float(h, s(0x10)));
        let (nx, ny, nz) = (float(h, s(0x24)), float(h, s(0x28)), float(h, s(0x2c)));
        let dot = (nz * vz + ny * vy) + nx * vx;
        let mut k = (0.0f32 - dot) * float(h, PUSH_SCALE);
        let floor = float(h, PUSH_FLOOR);
        if floor > k {
            k = floor;
        }
        put_float(h, s(8), nx * k + float(h, at(body, 0x88)));
        put_float(h, s(0xc), ny * k + float(h, at(body, 0x8c)));
        put_float(h, s(0x10), nz * k + float(h, at(body, 0x90)));
        h.set_velocity(object, s(8)).await;
        h.contact(object, s(8), 1).await;
        let (vx, vy, vz) = (float(h, s(8)), float(h, s(0xc)), float(h, s(0x10)));
        let squared = (vz * vz + vy * vy) + vx * vx;
        if squared > float(h, MOVES) {
            h.replica_physics(object).await;
            h.wake_now(object).await;
            h.wake(object).await;
        }
    }
}
