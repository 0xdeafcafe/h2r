//! Path build, first half (lane 12): `26f150` to `270640`, less the head's `26f3f0` and `270400`
//! ([`super::head`]) (docs/engine/sim-ai/ai-boundary.md, "Lanes for B", row 12).
//!
//! | Guest | Here | What it does |
//! |---|---|---|
//! | `26f150` | [`f26f150`] | whether a point's height is within the kind's limit of another's, then the retail reach test of each pair |
//! | `26f290` | [`f26f290`] | the kind's limit from the globals' table |
//! | `26f2d0`, `26f360` | [`f26f2d0`], [`f26f360`] | whether a height difference is in the band a record's flags name |
//! | `26f8f0` | [`f26f8f0`] | whether a record's plane faces up |
//! | `26f930`, `26fbf0`, `26fe20` | [`f26f930`], [`f26fbf0`], [`f26fe20`] | a unit's candidate records, by the marker kinds its flags name |
//! | `26f990`, `26fc80`, `26fe90` | [`f26f990`], [`f26fc80`], [`f26fe90`] | the candidate nearest an actor, and where on it |
//! | `270130` | [`f270130`] | the point of a candidate's segment nearest a point, kept a step from the ends |
//! | `270240`, `2702a0` | [`f270240`], [`f2702a0`] | the frame of a unit's node for a point, and one frame in another's |
//! | `270590`, `2705c0` | [`f270590`], [`f2705c0`] | a leg's fields |
//! | `270600` | [`f270600`] | whether a set holds a key |
//! | `270640` | [`f270640`] | where a request's legs stop being walkable |
//!
//! The actor, the path state and the unit's tag block are the guest's data until their writers are ported, so the
//! functions read and write them where they are ([`super::gm`]), as the head does. A buffer of candidate records
//! retail keeps on its stack is a Rust value of 28 words a record. The up vector `[[0x4687b0]]` is
//! [`fp::UP`](crate::fp::UP).
//!
//! `270240` takes `esi` too, the origin its callers hold there (`1420f0` reads it); `2702a0` passes its fifth stack word.

// A comparison written `!ja(a, b)` is retail's `comiss; jbe`: a NaN takes the branch.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use std::cmp::Ordering;

use sim_core::det;

use super::gm::{actor_at, r16, r32, rf, rv3, w8, w32};
use crate::actor_helpers::f1e4a50;
use crate::cx::AiCx;
use super::state::{self as st, NONE};
use crate::entry::{Args, Entry, Port, Reg, Ret, RetKind, Sig};
use crate::fp;
use crate::x::path as xp;
use crate::x::path_build as xb;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x26f150, "path::build::f26f150"),
    (0x26f290, "path::build::f26f290"),
    (0x26f2d0, "path::build::f26f2d0"),
    (0x26f360, "path::build::f26f360"),
    (0x26f8f0, "path::build::f26f8f0"),
    (0x26f930, "path::build::f26f930"),
    (0x26f990, "path::build::f26f990"),
    (0x26fbf0, "path::build::f26fbf0"),
    (0x26fc80, "path::build::f26fc80"),
    (0x26fe20, "path::build::f26fe20"),
    (0x26fe90, "path::build::f26fe90"),
    (0x270130, "path::build::f270130"),
    (0x270240, "path::build::f270240"),
    (0x2702a0, "path::build::f2702a0"),
    (0x270590, "path::build::f270590"),
    (0x2705c0, "path::build::f2705c0"),
    (0x270600, "path::build::f270600"),
    (0x270640, "path::build::f270640"),
];

/// Functions of this module called from outside the AI: `270640` reads the path state's records
/// ([`super::state`]), which only the ports hold past retail's limits.
pub const ENTRIES: &[Entry] =
    &[Entry::new(0x270640, Sig::new(&[Reg::Eax], 4, RetKind::Al), thunk_270640).replaces_guest().reads_no_tags()];

fn thunk_270640<'a>(
    cx: &'a mut AiCx<'_>,
    a: &'a Args,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>> {
    Box::pin(async move { Ret::al(f270640(cx, a.eax(), a.stack(0), a.stack(1), a.stack(2), a.stack(3)).await) })
}

/// `[0x4e034c]`: the globals whose table of per-kind numbers the tests read.
const TABLE_AT: u32 = 0x004e_034c;
/// `[0x44aed4]`: the largest finite `f32`, the nearest distance's start.
const FAR: f32 = f32::MAX;
/// `[0x45dbc0]`: `1.0`.
const ONE: f32 = 1.0;
/// `[0x45dbd4]`: `3.0`.
const THREE: f32 = 3.0;
/// `[0x45dc0c]`: `2.0`.
const TWO: f32 = 2.0;
/// `[0x45dbdc]`: `1e-4`.
const SMALL: f32 = f32::from_bits(0x38d1_b717);
/// `[0x45ddac]`: `0.95`, how far a candidate's plane must face up.
const UP_DOT: f32 = f32::from_bits(0x3f73_3333);
/// The words of a candidate record (0x70 bytes).
const RECORD: usize = 28;
/// The candidates one call gathers.
const CANDIDATES: u32 = 0x20;

/// `comiss a, b; ja`.
fn ja(a: f32, b: f32) -> bool {
    det::comiss(a.to_bits(), b.to_bits()) == Some(Ordering::Greater)
}

/// `comiss a, b; jb` (CF: below, or unordered).
fn jb(a: f32, b: f32) -> bool {
    matches!(det::comiss(a.to_bits(), b.to_bits()), None | Some(Ordering::Less))
}

/// `comiss a, b; jae` (not CF).
fn jae(a: f32, b: f32) -> bool {
    matches!(det::comiss(a.to_bits(), b.to_bits()), Some(Ordering::Greater | Ordering::Equal))
}

/// The number of kind `kind` at `offset` in the table `[[0x4e034c] + 0xcc]`: the table is there when the globals are and its
/// count at `+0xc8` is above zero, and the kind is 0 to 5.
fn table_at(cx: &mut AiCx<'_>, kind: i16) -> Option<u32> {
    if !(0..6).contains(&kind) {
        return None;
    }
    let globals = r32(cx, TABLE_AT);
    if globals == 0 || (r32(cx, globals + 0xc8) as i32) <= 0 {
        return None;
    }
    Some(r32(cx, globals + 0xcc))
}

/// `26f290` (`cx` a kind): the kind's number at `+0x80` of the table `[[0x4e034c] + 0xcc]`, or zero when the table, the
/// kind or the count says there is none.
pub fn f26f290(cx: &mut AiCx<'_>, kind: i16) -> f32 {
    match table_at(cx, kind) {
        Some(table) => rf(cx, table.wrapping_add((i32::from(kind) * 4) as u32).wrapping_add(0x80)),
        None => 0.0,
    }
}

/// `26f150` (`ax` a kind, `ecx` and stack 0 two points, `ebx` and stack 1 two points or 0): whether the heights allow the
/// pair. The heights are the points' third words. When the first of the second pair is above the other, or the stack-0
/// point is above the `ecx` one, the kind's band (`+0x98` of its table row) is held to the difference: a band that is not
/// zero ends the call with no unless it is above the larger difference. Then `fa1a0` tests the `ecx` point to the
/// stack-0 point under the kind's limit (`+0x80`), and when both of the second pair are present, the pair too. `al` is
/// the last test's.
pub async fn f26f150(cx: &mut AiCx<'_>, kind: i16, p1: u32, q1: u32, p2: u32, q2: u32) -> bool {
    let limit = f26f290(cx, kind);
    let (p1z, p2z) = (rf(cx, p1 + 8), rf(cx, p2 + 8));
    let both = q1 != 0 && q2 != 0;
    let mut gate = ja(p2z, p1z);
    if !gate && both {
        let (q1z, q2z) = (rf(cx, q1 + 8), rf(cx, q2 + 8));
        gate = ja(q1z, q2z);
    }
    if gate {
        let band = match table_at(cx, kind) {
            Some(table) => rf(cx, table.wrapping_add((i32::from(kind) * 4) as u32).wrapping_add(0x98)),
            None => 0.0,
        };
        let mut rise = rf(cx, p2 + 8) - rf(cx, p1 + 8);
        if both {
            let other = rf(cx, q1 + 8) - rf(cx, q2 + 8);
            if !ja(rise, other) {
                rise = other;
            }
        }
        // `ucomiss band, 0; jnp`: taken when equal.
        let zero = det::comiss(band.to_bits(), 0) == Some(Ordering::Equal);
        if !zero && !ja(band, rise) {
            return false;
        }
    }
    let (a, b) = (rv3(cx, p1), rv3(cx, p2));
    if !xb::ffa1a0(cx, a, b, limit).await {
        return false;
    }
    if !both {
        return true;
    }
    let (a, b) = (rv3(cx, q2), rv3(cx, q1));
    xb::ffa1a0(cx, a, b, limit).await
}

/// The band tests of `26f2d0` and `26f360`: for each of `kinds` (a bit of `mask` of the record's flags word, and
/// the table's `[+0, +4]` pair at `base + kind * 8`) whether `b.z - a.z` lies in the pair, ends included.
fn in_band(cx: &mut AiCx<'_>, flags: u32, kinds: u32, base: u32, a: u32, b: u32) -> bool {
    let globals = r32(cx, TABLE_AT);
    for i in 0..kinds {
        if flags & (1 << i) == 0 || globals == 0 {
            continue;
        }
        if (r32(cx, globals + 0xc8) as i32) <= 0 {
            continue;
        }
        let table = r32(cx, globals + 0xcc);
        let at = table.wrapping_add(i * 8).wrapping_add(base);
        let (lo, hi) = (rf(cx, at), rf(cx, at + 4));
        let delta = rf(cx, a + 8) - rf(cx, b + 8);
        if !jb(delta, lo) && jae(hi, delta) {
            return true;
        }
    }
    false
}

/// `26f2d0` (`ecx` a record, `ebx` a point, stack 0 a point): whether the height of `ebx`'s point above the other's is
/// within the band `[+0xb0, +0xb4]` of kind 1 or 2's row, for each of those kinds the record's flags (`+4`, bits 11 and 12)
/// name.
pub fn f26f2d0(cx: &mut AiCx<'_>, record: u32, a: u32, b: u32) -> bool {
    let flags = (r32(cx, record + 4) >> 10) & 6;
    in_band(cx, flags, 3, 0xb0, a, b)
}

/// `26f360` (`ecx` a record, `ebx` a point, stack 0 a point): as `26f2d0` for kinds 0 and 1 of the flags' low bits and
/// the bands at `+0xe0`.
pub fn f26f360(cx: &mut AiCx<'_>, record: u32, a: u32, b: u32) -> bool {
    let flags = r32(cx, record + 4) & 3;
    in_band(cx, flags, 2, 0xe0, a, b)
}

/// `26f8f0` (`ecx` a record): whether the record's plane (the vector at `+0x3c`) faces up past `0.95`.
pub fn f26f8f0(cx: &mut AiCx<'_>, record: u32) -> bool {
    let up = fp::UP;
    let z = up[2] * rf(cx, record + 0x44);
    let y = up[1] * rf(cx, record + 0x40);
    let dot = (z + y) + rf(cx, record + 0x3c) * up[0];
    ja(dot, UP_DOT)
}

/// One gathering stage: the flags bit that asks for it and the marker kind `b8d30` is asked for.
type Stage = (u32, u32);

const STAGES_A: [Stage; 2] = [(0x1, 0x0f00_0526), (0x2, 0x1100_0527)];
const STAGES_B: [Stage; 3] = [(0x20, 0x0f00_052a), (0x40, 0x1100_052b), (0x80, 0x1000_052c)];
const STAGES_C: [Stage; 2] = [(0x800, 0x1100_052f), (0x1000, 0x1000_0530)];

/// The loop of `26f930`, `26fbf0` and `26fe20`: each stage the flags name asks `b8d30` for the records of its marker kind,
/// into `buf` after the ones the stages before it made, for the room left. A stage after the first is skipped once the
/// count (16 bits, signed) has reached the room. The count is `si`, of 16 bits.
async fn gather(cx: &mut AiCx<'_>, room: u32, unit: u32, buf: &mut [u32], flags: u32, stages: &[Stage]) -> i16 {
    let limit = room as i16;
    let mut made: u32 = 0;
    for (k, &(mask, marker)) in stages.iter().enumerate() {
        if k > 0 && (made as i16) >= limit {
            break;
        }
        if flags & mask == 0 {
            continue;
        }
        if k == 0 {
            assert!(room as usize * RECORD <= buf.len(), "sim-ai: gather (0x26f930): {room} records do not fit the buffer");
            made = xb::fb8d30_records(cx, unit, marker, room, buf).await;
        } else {
            let first = i32::from(made as i16);
            assert!(first >= 0, "sim-ai: gather (0x26f930): a negative count {first} would write before the buffer");
            let at = first as usize * RECORD;
            assert!(at <= buf.len(), "sim-ai: gather (0x26f930): the count {first} is past the buffer");
            let left = room.wrapping_sub(made);
            let got = xb::fb8d30_records(cx, unit, marker, left, &mut buf[at..]).await;
            made = made.wrapping_add(got);
        }
    }
    made as i16
}

/// `26f930` (`eax` the room in records, stack: a unit, the buffer of 28-word records, the flags word): the records of the
/// unit's markers of kind `0x0f000526` (flags bit 0), then of `0x11000527` (bit 1) after them. The count.
pub async fn f26f930(cx: &mut AiCx<'_>, room: u32, unit: u32, buf: &mut [u32], flags: u32) -> i16 {
    gather(cx, room, unit, buf, flags, &STAGES_A).await
}

/// `26fbf0` (as `26f930`): the kinds `0x0f00052a` (flags bit 5), `0x1100052b` (bit 6) and `0x1000052c` (bit 7).
pub async fn f26fbf0(cx: &mut AiCx<'_>, room: u32, unit: u32, buf: &mut [u32], flags: u32) -> i16 {
    gather(cx, room, unit, buf, flags, &STAGES_B).await
}

/// `26fe20` (as `26f930`): the kinds `0x1100052f` (flags bit 11) and `0x10000530` (bit 12).
pub async fn f26fe20(cx: &mut AiCx<'_>, room: u32, unit: u32, buf: &mut [u32], flags: u32) -> i16 {
    gather(cx, room, unit, buf, flags, &STAGES_C).await
}

fn word(record: &[u32], offset: usize) -> f32 {
    f32::from_bits(record[offset / 4])
}

/// The three-term dot of a record's plane with the up vector, in the order the pickers sum it: the `+0x3c` word by up's
/// first, plus the `+0x44` word by its third, plus the `+0x40` word by its second.
fn faces_up(record: &[u32]) -> bool {
    let up = fp::UP;
    let a = word(record, 0x3c) * up[0];
    let b = word(record, 0x44) * up[2];
    let c = word(record, 0x40) * up[1];
    ja((a + b) + c, UP_DOT)
}

/// What the three pickers start with: the actor's record and the flags of its character's movement block, or none (an
/// actor with no such block picks nothing).
fn start(cx: &mut AiCx<'_>, handle: u32) -> Option<(u32, u32)> {
    let actor = actor_at(cx, handle);
    let character = r32(cx, actor + 0x54);
    let block = f1e4a50(cx, character);
    if block == 0 {
        return None;
    }
    Some((actor, u32::from(r16(cx, block + 0x1c))))
}

fn write_record(cx: &mut AiCx<'_>, to: u32, record: &[u32]) {
    for (i, w) in record.iter().enumerate() {
        w32(cx, to + 4 * i as u32, *w);
    }
}

/// `270130`, as a value: the point of the record's segment (from `+0x60`, along `+0x54`, for `+0x6c`) nearest `point`,
/// the distance along it kept `step` from either end when the segment is longer than two steps.
fn segment_point(record: &[u32], point: [f32; 3], step: f32) -> [f32; 3] {
    let len = word(record, 0x6c);
    let origin = [word(record, 0x60), word(record, 0x64), word(record, 0x68)];
    if !ja(len, 0.0) {
        return origin;
    }
    let dir = [word(record, 0x54), word(record, 0x58), word(record, 0x5c)];
    let dz = point[2] - origin[2];
    let dy = point[1] - origin[1];
    let dx = point[0] - origin[0];
    let along_x = dx * dir[0];
    let along_z = dir[2] * dz;
    let along_y = dir[1] * dy;
    let mut t = (along_z + along_y) + along_x;
    if ja(0.0, t) {
        t = 0.0;
    } else if ja(t, len) {
        t = len;
    }
    if ja(len, step * TWO) {
        if ja(step, t) {
            t = step;
        } else {
            let far = len - step;
            if ja(t, far) {
                t = far;
            }
        }
    } else if ja(0.0, t) {
        t = 0.0;
    } else if ja(t, len) {
        t = len;
    }
    [dir[0] * t + origin[0], dir[1] * t + origin[1], dir[2] * t + origin[2]]
}

/// `270130` (`eax` a record, `ecx` a vector out, `edx` a point, stack 0 the step): the point of the record's segment
/// nearest the point, into the vector. Always true.
pub fn f270130(cx: &mut AiCx<'_>, record: u32, out: u32, point: u32, step: f32) -> bool {
    let words: Vec<u32> = (0..RECORD as u32).map(|i| r32(cx, record + 4 * i)).collect();
    let near = segment_point(&words, rv3(cx, point), step);
    for (i, v) in near.into_iter().enumerate() {
        w32(cx, out + 4 * i as u32, v.to_bits());
    }
    true
}

/// `26f990` (`eax` an actor's handle, stack: a unit, the step, the record out, a vector out or 0): of the candidates the
/// unit's `26f930` kinds make (for the flags of the actor's character's movement block), the one whose plane faces up
/// and whose nearest segment point is least far from the actor, weighed by how the segment lies: the distance, on the
/// x87, times `3 / (1 + 2 |along|)` where `along` is the plane's dot with the offset. The record goes to the first out
/// and the nearest point to the second. `al` is whether there was one.
pub async fn f26f990(cx: &mut AiCx<'_>, handle: u32, unit: u32, step: f32, to: u32, point_to: u32) -> bool {
    let Some((actor, flags)) = start(cx, handle) else {
        return false;
    };
    let mut buf = vec![0u32; CANDIDATES as usize * RECORD];
    let count = f26f930(cx, CANDIDATES, unit, &mut buf, flags).await;
    if count <= 0 {
        return false;
    }
    let mut best = FAR;
    let mut chosen: i16 = -1;
    let mut chosen_point = [0.0f32; 3];
    for i in 0..count {
        let record = &buf[i as usize * RECORD..(i as usize + 1) * RECORD];
        if !faces_up(record) {
            continue;
        }
        let pos = rv3(cx, actor + 0x238);
        let near = segment_point(record, pos, step);
        let x = fp::x87();
        let ld = |v: f32| fp::ld(&x, v);
        let ex = x.sub(ld(pos[0]), ld(near[0]));
        let ey = x.sub(ld(pos[1]), ld(near[1]));
        let ez = x.sub(ld(pos[2]), ld(near[2]));
        let mut dx = f32::from_bits(x.store32(ex));
        let mut dy = f32::from_bits(x.store32(ey));
        let mut dz = f32::from_bits(x.store32(ez));
        // `fst` stored `dz` and kept the wide value, which `fmul` squares against the stored one.
        let zz = x.mul(ez, ld(dz));
        let sum = x.add(zz, x.mul(ld(dy), ld(dy)));
        let sum = x.add(sum, x.mul(ld(dx), ld(dx)));
        let root = x.sqrt(sum);
        let mut len = f32::from_bits(x.store32(root));
        if fp::above(&x, ld(SMALL), x.abs(root)) {
            len = 0.0;
        } else {
            let inverse = ONE / len;
            dx *= inverse;
            dy *= inverse;
            dz *= inverse;
        }
        let along = x.add(
            x.add(x.mul(ld(dz), ld(word(record, 0x50))), x.mul(ld(dy), ld(word(record, 0x4c)))),
            x.mul(ld(dx), ld(word(record, 0x48))),
        );
        let doubled = x.add(x.abs(along), x.abs(along));
        let weight = x.div(ld(THREE), x.add(doubled, ld(ONE)));
        let score = x.mul(weight, ld(len));
        if fp::above(&x, ld(best), score) {
            best = f32::from_bits(x.store32(score));
            chosen = i;
            chosen_point = near;
        }
    }
    if chosen == -1 {
        return false;
    }
    let record = &buf[chosen as usize * RECORD..(chosen as usize + 1) * RECORD];
    write_record(cx, to, record);
    if point_to != 0 {
        for (i, v) in chosen_point.into_iter().enumerate() {
            w32(cx, point_to + 4 * i as u32, v.to_bits());
        }
    }
    true
}

/// How the pickers that keep the nearest by a plain squared distance finish: the chosen record goes to `to`; when `point_to`
/// is set the segment's point goes there (`270130`, from the actor's position, with `step`), and a failed `270130` leaves the
/// record's own `+0x60`.
fn finish(cx: &mut AiCx<'_>, actor: u32, record: &[u32], to: u32, point_to: u32, step: f32) {
    write_record(cx, to, record);
    if point_to == 0 {
        return;
    }
    if !f270130(cx, to, point_to, actor + 0x238, step) {
        for i in 0..3 {
            let v = r32(cx, to + 0x60 + 4 * i);
            w32(cx, point_to + 4 * i, v);
        }
    }
}

/// `26fc80` (`eax` an actor's handle, `ebx` a vector out or 0, stack: a unit, the step, the record out): of the candidates
/// of `26fbf0`'s kinds whose plane faces up, the one whose own point (`+0x60`) is nearest the actor by squared distance;
/// the record goes out and, when asked, the nearest point of its segment to the actor. `al` is whether there was one.
pub async fn f26fc80(cx: &mut AiCx<'_>, handle: u32, point_to: u32, unit: u32, step: f32, to: u32) -> bool {
    let Some((actor, flags)) = start(cx, handle) else {
        return false;
    };
    let mut buf = vec![0u32; CANDIDATES as usize * RECORD];
    let count = f26fbf0(cx, CANDIDATES, unit, &mut buf, flags).await;
    if count <= 0 {
        return false;
    }
    let mut best = FAR;
    let mut chosen: i16 = -1;
    for i in 0..count {
        let record = &buf[i as usize * RECORD..(i as usize + 1) * RECORD];
        if !faces_up(record) {
            continue;
        }
        let pos = rv3(cx, actor + 0x238);
        let y = pos[1] - word(record, 0x64);
        let x = pos[0] - word(record, 0x60);
        let z = pos[2] - word(record, 0x68);
        let squared = (z * z + y * y) + x * x;
        if ja(best, squared) {
            best = squared;
            chosen = i;
        }
    }
    if chosen == -1 {
        return false;
    }
    let record: Vec<u32> = buf[chosen as usize * RECORD..(chosen as usize + 1) * RECORD].to_vec();
    finish(cx, actor, &record, to, point_to, step);
    true
}

/// The squared distance from `pos` to the record's segment, for `26fe90`: the segment's vector is the direction times the
/// length; a vector no longer than `1e-4` squared makes the record's own point the nearest.
fn segment_distance(record: &[u32], pos: [f32; 3]) -> f32 {
    let len = word(record, 0x6c);
    let ex = word(record, 0x54) * len;
    let ey = word(record, 0x58) * len;
    let ez = word(record, 0x5c) * len;
    let squared = (ez * ez + ey * ey) + ex * ex;
    if ja(squared, SMALL) {
        let py = pos[1] - word(record, 0x64);
        let pz = pos[2] - word(record, 0x68);
        let px = pos[0] - word(record, 0x60);
        let along = (pz * ez + py * ey) + px * ex;
        let t = along / squared;
        let t = if ja(0.0, t) {
            0.0
        } else if ja(t, ONE) {
            ONE
        } else {
            t
        };
        let back = 0.0f32 - t;
        let qy = ey * back + py;
        let qz = ez * back + pz;
        let qx = back * ex + px;
        (qz * qz + qy * qy) + qx * qx
    } else {
        let y = word(record, 0x64) - pos[1];
        let x = word(record, 0x60) - pos[0];
        let z = word(record, 0x68) - pos[2];
        (z * z + y * y) + x * x
    }
}

/// `26fe90` (as `26fc80`, with `26fe20`'s kinds): the candidate whose whole segment (not its start) is nearest the actor by
/// squared distance.
pub async fn f26fe90(cx: &mut AiCx<'_>, handle: u32, point_to: u32, unit: u32, step: f32, to: u32) -> bool {
    let Some((actor, flags)) = start(cx, handle) else {
        return false;
    };
    let mut buf = vec![0u32; CANDIDATES as usize * RECORD];
    let count = f26fe20(cx, CANDIDATES, unit, &mut buf, flags).await;
    if count <= 0 {
        return false;
    }
    let mut best = FAR;
    let mut chosen: i16 = -1;
    for i in 0..count {
        let record = &buf[i as usize * RECORD..(i as usize + 1) * RECORD];
        if !faces_up(record) {
            continue;
        }
        let squared = segment_distance(record, rv3(cx, actor + 0x238));
        if ja(best, squared) {
            best = squared;
            chosen = i;
        }
    }
    if chosen == -1 {
        return false;
    }
    let record: Vec<u32> = buf[chosen as usize * RECORD..(chosen as usize + 1) * RECORD].to_vec();
    finish(cx, actor, &record, to, point_to, step);
    true
}

/// Three words of the guest at `at`.
fn rw3(cx: &mut AiCx<'_>, at: u32) -> [u32; 3] {
    [r32(cx, at), r32(cx, at + 4), r32(cx, at + 8)]
}

/// `270240`'s frames: the frame of the unit's node `(a, b)` (`10f9b0`) composed (`142a60`) with the frame looking along the
/// point from the origin (`1420f0`), into `product`. Whether the node had a frame; `product` is left alone when not.
async fn frame_into(cx: &mut AiCx<'_>, a: u32, b: u32, origin: [u32; 3], unit: u32, point: [u32; 3], product: &mut [u32; xb::MATRIX]) -> bool {
    let Some(node) = xb::f10f9b0(cx, unit, a, b).await else {
        return false;
    };
    let up = r32(cx, 0x0046_87b0);
    let looking = xb::f1420f0(cx, up, point, origin).await;
    xb::f142a60(cx, &looking, &node, product).await;
    true
}

/// `270240` (`edx` and `ecx` two words, `esi` a pointer to the origin, stack: the unit, a pointer to the point, a pointer
/// to the 13-word matrix out): the frame of the unit's node `(a, b)` looking along the point from the origin, into the
/// matrix. `al` is whether the node had a frame.
pub async fn f270240(cx: &mut AiCx<'_>, a: u32, b: u32, origin: u32, unit: u32, point: u32, out: u32) -> bool {
    let mut product: [u32; xb::MATRIX] = std::array::from_fn(|i| r32(cx, out + 4 * i as u32));
    let (origin, point) = (rw3(cx, origin), rw3(cx, point));
    if !frame_into(cx, a, b, origin, unit, point, &mut product).await {
        return false;
    }
    for (i, w) in product.into_iter().enumerate() {
        w32(cx, out + 4 * i as u32, w);
    }
    true
}

/// `270240` over the origin and the point as values the caller holds (`270400`'s `p2` and `p1`): the 13-word matrix the frame
/// leaves, none when the unit's node has no frame (retail leaves the matrix it was given, which `270400` does not read then).
pub async fn f270240_at(cx: &mut AiCx<'_>, a: u32, b: u32, origin: [f32; 3], unit: u32, point: [f32; 3]) -> Option<[u32; xb::MATRIX]> {
    let mut product = [0u32; xb::MATRIX];
    frame_into(cx, a, b, origin.map(f32::to_bits), unit, point.map(f32::to_bits), &mut product).await.then_some(product)
}

/// `2702a0` (`eax` an actor's handle; stack: two words `a` and `b`, two words `c` and `d`, the origin pointer (`esi` of
/// `270240`), a pointer to the point, a vector out for the position, a vector out for the cast's point, a vector out for the
/// facing and a word out for the sector): the frame of the actor's unit node `(a, b)` (`270240`), and of `(c, d)` (`10f9b0`)
/// inverted (`141590`) and composed with the first (`142a60`). The second's position goes to the position out and its
/// first row to the facing out; when the cast's point or the sector is wanted, `26d100` casts from the position along the
/// up vector. `al` is whether both frames were there.
#[allow(clippy::too_many_arguments)]
pub async fn f2702a0(
    cx: &mut AiCx<'_>,
    handle: u32,
    a: u32,
    b: u32,
    c: u32,
    d: u32,
    origin: u32,
    point: u32,
    position_to: u32,
    cast_to: u32,
    facing_to: u32,
    sector_to: u32,
) -> bool {
    let actor = actor_at(cx, handle);
    let unit = r32(cx, actor + 0x18);
    let mut node = [0u32; xb::MATRIX];
    let (origin, point) = (rw3(cx, origin), rw3(cx, point));
    if !frame_into(cx, a, b, origin, unit, point, &mut node).await {
        return false;
    }
    let Some(second) = xb::f10f9b0(cx, unit, c, d).await else {
        return false;
    };
    let inverse = xb::f141590(cx, &second).await;
    let mut product = second;
    xb::f142a60(cx, &node, &inverse, &mut product).await;
    if position_to != 0 {
        for i in 0..3 {
            w32(cx, position_to + 4 * i as u32, product[10 + i]);
        }
    }
    if facing_to != 0 {
        for i in 0..3 {
            w32(cx, facing_to + 4 * i as u32, product[1 + i]);
        }
    }
    if cast_to != 0 || sector_to != 0 {
        let up = r32(cx, 0x0046_87b0);
        let sector = xp::f26d100(cx, up, cast_to, [product[10], product[11], product[12]]).await;
        if sector_to != 0 {
            w32(cx, sector_to, sector);
        }
    }
    true
}

/// `270590` (`eax` a four-word source, `ecx` a leg, stack 0 a word): marks the leg (`+0x10` is 1), copies the source to
/// `+0x14` and puts the word at `+0x24`.
pub fn f270590(cx: &mut AiCx<'_>, source: u32, leg: u32, word: u32) {
    w8(cx, leg + 0x10, 1);
    for i in 0..4 {
        let v = r32(cx, source + 4 * i);
        w32(cx, leg + 0x14 + 4 * i, v);
    }
    w32(cx, leg + 0x24, word);
}

/// `2705c0` (`eax` a leg, `ecx` a three-word source, `xmm0` a float, stack: a word, a float, a byte): marks the leg (`+0x28`
/// is 1), copies the source to `+0x2c`, and puts the float at `+0x3c`, the word at `+0x38`, the second float at `+0x40` and
/// the byte at `+0x44`.
pub fn f2705c0(cx: &mut AiCx<'_>, leg: u32, source: u32, first: f32, word: u32, second: f32, flag: u8) {
    w8(cx, leg + 0x28, 1);
    for i in 0..3 {
        let v = r32(cx, source + 4 * i);
        w32(cx, leg + 0x2c + 4 * i, v);
    }
    w32(cx, leg + 0x3c, first.to_bits());
    w32(cx, leg + 0x38, word);
    w32(cx, leg + 0x40, second.to_bits());
    w8(cx, leg + 0x44, flag);
}

/// `270600` (`edx` a set, `ebx` a key): whether one of the set's entries (a signed word count at `+2`; entries of eight
/// bytes from `+4`, a word that is `0xffff` and then the key at `+8`) holds the key and has its bit (the entry's number mod
/// 32) in the set's signed word at `+0`.
pub fn f270600(cx: &mut AiCx<'_>, set: u32, key: u32) -> bool {
    let count = r16(cx, set + 2) as i16;
    let mut i: i16 = 0;
    while i < count {
        let at = set.wrapping_add((i32::from(i) * 8) as u32);
        if r16(cx, at + 4) == 0xffff && r32(cx, at + 8) == key {
            let bit = 1u32 << (i as u8 & 31);
            let held = i32::from(r16(cx, set) as i16) as u32;
            if held & bit != 0 {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// `270640` (`eax` the path state; stack: a located point (a vector and its sector word at `+0xc`), a sector word, a byte
/// out, a four-word out; `ret 0x10`): from the state's record for the sector (`272700`), walks the records along their
/// `+2` links while they are in the point's sector and the trace to each record's point (`26c4e0`, from the point)
/// goes through. The byte is 1 and the out is the state's start (`+0x14`) when the walk reached the end of the list;
/// otherwise the byte is 0 and the out is the last record walked to (`+0x18`). `al` is whether the state had a record for
/// the sector. An entry that replaces the guest's body: its lifted caller is `1adff0`.
pub async fn f270640(cx: &mut AiCx<'_>, state: u32, point: u32, sector: u32, reached_to: u32, out: u32) -> bool {
    let index = st::find(cx, state, sector);
    if index == NONE {
        return false;
    }
    let mut last = index;
    let mut next = st::parent(cx, state, last);
    while next != NONE {
        if r16(cx, point + 0xc) != st::r16_of(cx, state, next, 0x24) {
            break;
        }
        let tag = st::r32_of(cx, state, next, 8);
        let world = r32(cx, state + 0x8c);
        // `26c4e0` reads the record's point through its address.
        let to = st::stage(cx, state, next, 0) + 0x18;
        if xb::f26c4e0_at(cx, point, to, world, sector, tag, 0).await {
            break;
        }
        last = next;
        next = st::parent(cx, state, next);
    }
    if st::parent(cx, state, last) == NONE {
        w8(cx, reached_to, 1);
        for i in 0..4 {
            let v = r32(cx, state + 0x14 + 4 * i);
            w32(cx, out + 4 * i, v);
        }
    } else {
        w8(cx, reached_to, 0);
        for i in 0..4 {
            let v = st::r32_of(cx, state, last, 0x18 + 4 * i);
            w32(cx, out + 4 * i, v);
        }
    }
    true
}

#[cfg(test)]
#[path = "build_tests.rs"]
mod tests;
