//! Path build, second half (lane 13): the path state's setup and its search loop, `270750` to `271630`
//! (docs/rewrites/sim-ai/ai-boundary.md, "Lanes for B", row 13; the region is described in [`super::search`]).
//! `270930` and `270d90` are [`super::head`]'s.
//!
//! The path state `b` (docs/rewrites/sim-ai/ai-port-plan.md, "Lane 3") is the guest's data: the island reads and
//! writes it where it is, as [`super::head`] does. Its list of 0x44-byte records starts at `+0xb0` (`+0xae` counts
//! them), its open list is at `+0x110b0` and its hash of sectors at `+0x120b6` ([`super::head`] has the rest).
//!
//! | Guest | Here | What it does |
//! |---|---|---|
//! | `270750` | [`f270750`] | the best record for a key: its cost, the distance to the goal, and the direction to take |
//! | `271300` | [`f271300`] | the state's reset for a new request |
//! | `2713c0` | [`f2713c0`] | the goal and its limit |
//! | `2713f0` | [`f2713f0`] | the first record, from the start's sector |
//! | `2715a0` | [`f2715a0`] | the search of one request: first record, loop, and the retry counter |
//! | `271630` | [`f271630`] | the search loop: the cheapest record, its edges, and the records they make |
//!
//! `27084e` is the padding inside `270750` that the census takes for a function: it has no port.
//!
//! The x87 sequences run on [`Fx`], one instruction at a time. `210970` leaves its distance in `st0` at 53
//! bits, and its callers here add to it before they round, so [`distance`] is that function's body over [`Fx`]
//! (a `Ret` carries an `f32`).

// A comparison written `!(a > b)` is retail's `comiss; jbe`: a NaN takes the branch.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::gm::{copy, r8, r16, r32, rf, rv3, w8, w16, w32, wf};
use crate::cx::AiCx;
use crate::entry::{Entry, Port};
use crate::fp;
use crate::fx::{Fx, jbe};
use crate::x::{self, path as xp, path_build as xb};

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x270750, "path::build2::f270750"),
    (0x271300, "path::build2::f271300"),
    (0x2713c0, "path::build2::f2713c0"),
    (0x2713f0, "path::build2::f2713f0"),
    (0x2715a0, "path::build2::f2715a0"),
    (0x271630, "path::build2::f271630"),
];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[];

/// `[0x44aed4]`: the largest `f32`, the cost of nothing.
pub(crate) const FLT_MAX: f32 = f32::MAX;
/// `[0x44ae88]`: `0.8`, the cost along the way a direction is taken from.
const REACH: f32 = 0.8;
/// `[0x45dc00]`: `10.0`, what a distance is scaled by for a record's integer cost.
const COST_SCALE: f32 = 10.0;
/// `[0x45df28]`: `-1000.0`, what the start's `+0x1c` must be above.
const LEAST: f32 = -1000.0;
/// The size of a record of the state's list, from `+0xb0`.
const RECORD: i32 = 0x44;

/// A record's address: the state `b`, from `+0xb0`, the record's number sign extended.
pub(crate) fn record_at(b: u32, index: u16) -> u32 {
    b.wrapping_add(0xb0).wrapping_add((i32::from(index as i16) * RECORD) as u32)
}

/// The 16 bytes of the point at `at` (three floats and the sector word).
fn point_at(cx: &mut AiCx<'_>, at: u32) -> [u32; 4] {
    [r32(cx, at), r32(cx, at + 4), r32(cx, at + 8), r32(cx, at + 0xc)]
}

/// `210970` (`eax` the point `a`, `edi` the point `b`; the distance in `st0`): the squared length is summed in `f32`
/// and its root taken on the x87, which is left on `x`. A point is its four words (the sector in the low half of the
/// last). Two points of one sector are subtracted as they are, in the order `b.x - a.x`, `b.z - a.z`, `b.y - a.y`
/// and summed `x*x + z*z + y*y`; otherwise each is put in the world (`210850`) and the sum is `z*z + y*y + x*x`.
async fn distance(cx: &mut AiCx<'_>, x: &mut Fx, a: [u32; 4], b: [u32; 4]) {
    let sum = if a[3] as u16 == b[3] as u16 {
        let (p, q) = (vec3_of(a), vec3_of(b));
        let (dx, dz, dy) = (q[0] - p[0], q[2] - p[2], q[1] - p[1]);
        (dx * dx + dz * dz) + dy * dy
    } else {
        let p = x::game::f210850(cx, a).await;
        let q = x::game::f210850(cx, b).await;
        let (dz, dy, dx) = (q[2] - p[2], q[1] - p[1], q[0] - p[0]);
        (dz * dz + dy * dy) + dx * dx
    };
    x.fld(sum);
    x.fsqrt();
}

fn vec3_of(p: [u32; 4]) -> [f32; 3] {
    [f32::from_bits(p[0]), f32::from_bits(p[1]), f32::from_bits(p[2])]
}

/// `270750` (`eax` a point `p`, `edx` a key, `ecx` the path state `b`; stack: `out_cost`, `out_near`, `out_dir`, each
/// a pointer, the last two optional; `ret 0xc`): finds the state's record for the key (`272700`). With none, `out_near`
/// and `out_cost` are the largest float, `out_dir` is the zero vector, and the answer is false. Otherwise `out_cost` is
/// the distance from the record's point to `p` plus the record's `+0x30`, `out_near` is, when the state asks for an
/// extra goal (`+0x28`), the distance from the point of the way nearest it (`272740`) to the extra centre (`+0x2c`),
/// held to the record's `+0x2c`, and 0 when it does not. And, when `out_dir` is given, the chain of records from this
/// one back to the first has its links turned about (each record's `+0` the one before it), the chain is walked from
/// the end while the costs along it (the records' `+0x28`) stay under `0.8`, and `out_dir` is the unit vector from the
/// state's start (`+0x14`) to the point it stops at (`p` when it walked to the first, else the point of the record
/// before the one it stopped at).
pub async fn f270750(cx: &mut AiCx<'_>, p: u32, key: u32, b: u32, out_cost: u32, out_near: u32, out_dir: u32) -> bool {
    let index = xp::f272700(cx, b, key).await;
    if index == 0xffff {
        if out_near != 0 {
            wf(cx, out_near, FLT_MAX);
        }
        if out_dir != 0 {
            for (i, v) in fp::ZERO.into_iter().enumerate() {
                wf(cx, out_dir + 4 * i as u32, v);
            }
        }
        wf(cx, out_cost, FLT_MAX);
        return false;
    }
    let rec = record_at(b, index);
    let mut x = Fx::new();
    let (here, there) = (point_at(cx, rec + 0x18), point_at(cx, p));
    distance(cx, &mut x, here, there).await;
    x.fadd(rf(cx, rec + 0x30));
    let cost = x.fstp();
    let near = if r8(cx, b + 0x28) != 0 {
        let pa = point_at(cx, rec + 0x18);
        let pb = point_at(cx, p);
        let from = x::game::f210850(cx, pa).await;
        let to = x::game::f210850(cx, pb).await;
        let q = xb::f272740(cx, from, to, b + 0x2c).await;
        let c = rv3(cx, b + 0x2c);
        let mut x = Fx::new();
        x.fld(q[0]);
        x.fsub(c[0]);
        x.fld(q[1]);
        x.fsub(c[1]);
        x.fld(q[2]);
        x.fsub(c[2]);
        x.fld_st(0);
        x.mul_st(1);
        x.fld_st(3);
        x.mul_st(4);
        x.faddp(1);
        x.fld_st(2);
        x.mul_st(3);
        x.faddp(1);
        x.fsqrt();
        x.fstp_st(3);
        x.fstp_st(0);
        x.fstp_st(0);
        let away = x.fstp();
        let limit = rf(cx, rec + 0x2c);
        let mut x = Fx::new();
        x.fld(limit);
        x.fld(away);
        let flags = x.fcomip(1);
        x.pop();
        if jbe(flags) { away } else { limit }
    } else {
        0.0
    };
    if out_near != 0 {
        wf(cx, out_near, near);
    }
    wf(cx, out_cost, cost);
    if out_dir == 0 {
        return true;
    }
    // The chain's links turned about: each record keeps the one it came after.
    let mut before = 0xffffu16;
    let mut at = index;
    loop {
        let r = record_at(b, at);
        w16(cx, r, before);
        before = at;
        at = r16(cx, r + 2);
        if at == 0xffff {
            break;
        }
    }
    // `before` is the last record, never -1 here (the chain starts at a record that was found).
    let mut along = 0.0f32;
    let mut at = before;
    let mut last = record_at(b, at);
    let target = loop {
        if !(REACH > along) {
            break if at == 0xffff { p } else { last + 0x18 };
        }
        last = record_at(b, at);
        along = rf(cx, last + 0x28) + along;
        at = r16(cx, last);
        if at == 0xffff {
            break p;
        }
    };
    xb::f210be0(cx, out_dir, b + 0x14, target).await;
    let mut v = rv3(cx, out_dir);
    x::math::f30bf0(cx, &mut v);
    for (i, c) in v.into_iter().enumerate() {
        wf(cx, out_dir + 4 * i as u32, c);
    }
    true
}

/// `271300` (`eax` the path state `b`, `ecx` a pointer to the 28-byte constraint or 0, `ebx` a pointer to the 28-byte
/// movement words or 0; stack: a pointer to the request's 20 words, a cache pointer; `ret 8`): the state starts over.
/// The state byte `+0x54`, the best record `+0x90`, the record count `+0xae` and the open count `+0x110b0` are
/// cleared; the constraint is copied to `+0x70` (or its two words cleared); the element at `+0x8c` is the structure
/// bsp's (`[[0x4e0348] + 0xc8]`, none when it holds no element); the request is copied to `+0`; the cache goes
/// to `+0x50`; `+0xac` is cleared; the movement words are copied to `+0x140b8`, or that block (28 bytes) cleared;
/// and `+0x14188` is cleared.
pub fn f271300(cx: &mut AiCx<'_>, b: u32, constraint: u32, movement: u32, request: u32, cache: u32) {
    w8(cx, b + 0x54, 0);
    w16(cx, b + 0x90, 0xffff);
    w16(cx, b + 0xae, 0);
    w16(cx, b + 0x110b0, 0);
    if constraint != 0 {
        copy(cx, b + 0x70, constraint, 28);
    } else {
        w16(cx, b + 0x70, 0);
        w16(cx, b + 0x72, 0);
    }
    let bsp = r32(cx, 0x004e_0348);
    let element = if r32(cx, bsp + 0xc4) as i32 > 0 { r32(cx, bsp + 0xc8) } else { 0 };
    w32(cx, b + 0x8c, element);
    copy(cx, b, request, 80);
    w32(cx, b + 0x50, cache);
    w8(cx, b + 0xac, 0);
    if movement != 0 {
        copy(cx, b + 0x140b8, movement, 28);
    } else {
        for i in 0..7 {
            w32(cx, b + 0x140b8 + 4 * i, 0);
        }
    }
    w16(cx, b + 0x14188, 0);
}

/// `2713c0` (`eax` a pointer to the goal's four words, `ecx` the path state `b`, stack 0 a word, `xmm0` a float; `ret 4`):
/// the state has a goal (`+0x54`): its point is copied to `+0x58`, the word goes to `+0x68` and the float to `+0x6c`.
pub fn f2713c0(cx: &mut AiCx<'_>, goal: u32, b: u32, word: u32, limit: f32) {
    w8(cx, b + 0x54, 1);
    copy(cx, b + 0x58, goal, 16);
    w32(cx, b + 0x68, word);
    wf(cx, b + 0x6c, limit);
}

/// `2713f0` (`esi` the path state `b`): the first record, for the start's sector (`+0x24`) of the state's element
/// (`+0x8c`). False when there is no element, the sector is outside it, or the start's `+0x1c` is not above `-1000`;
/// and when there is a goal, when its distance (ten times it, truncated) is `0x7fff` or more. The record is the next
/// of the list (`+0xae` counts them): no parent (`+2` and `+4` are -1), the sector at `+8`, the start's point at `+0x18`,
/// the cost `+0x28` and `+0x30` and `+0x34` zero, `+0x2c` the largest float, the distance at `+0x38`, the integer cost at
/// `+0x3c`, the sector's flags (bit 12 at `+0xc`, any of `0x3c0` at `+0xd`), and `+0x10` and `+0x14` -1. With a goal it is
/// also the state's best (`+0x90`, with the start's point at `+0x9c` and the distance at `+0x94` and `+0x98`). It is put
/// in the sector's bucket (`+0x120b6`, by the sector's low nine bits) and on the open list (`271fd0`).
pub async fn f2713f0(cx: &mut AiCx<'_>, b: u32) -> bool {
    let element = r32(cx, b + 0x8c);
    if element == 0 {
        return false;
    }
    let sector = r32(cx, b + 0x24);
    if (sector as i32) < 0 || sector as i32 >= r32(cx, element) as i32 {
        return false;
    }
    if !(rf(cx, b + 0x1c) > LEAST) {
        return false;
    }
    let goal = r8(cx, b + 0x54) != 0;
    let (away, cost) = if goal {
        let mut x = Fx::new();
        let (a, g) = (point_at(cx, b + 0x14), point_at(cx, b + 0x58));
        distance(cx, &mut x, a, g).await;
        let away = x.fst();
        x.fmul(COST_SCALE);
        let cost = x.ftol();
        if cost >= 0x7fff {
            return false;
        }
        (away, cost)
    } else {
        (0.0, 0)
    };
    let flags_at = r32(cx, element + 4).wrapping_add(sector.wrapping_mul(8));
    let count = r16(cx, b + 0xae);
    let r = record_at(b, count);
    w16(cx, b + 0xae, count.wrapping_add(1));
    w16(cx, r + 2, 0xffff);
    w32(cx, r + 4, u32::MAX);
    w32(cx, r + 8, sector);
    copy(cx, r + 0x18, b + 0x14, 16);
    wf(cx, r + 0x28, 0.0);
    wf(cx, r + 0x30, 0.0);
    wf(cx, r + 0x2c, FLT_MAX);
    wf(cx, r + 0x34, 0.0);
    wf(cx, r + 0x38, away);
    w16(cx, r + 0x3c, cost as u16);
    w16(cx, r + 0x3e, 0);
    let flags = r16(cx, flags_at);
    w8(cx, r + 0xc, (flags >> 12 & 1) as u8);
    w8(cx, r + 0xe, 0);
    w8(cx, r + 0xd, u8::from(flags & 0x3c0 != 0));
    w16(cx, r + 0x10, 0xffff);
    w32(cx, r + 0x14, u32::MAX);
    if goal {
        copy(cx, b + 0x9c, b + 0x14, 16);
        w16(cx, b + 0x90, count);
        wf(cx, b + 0x94, away);
        wf(cx, b + 0x98, away);
    }
    let bucket = (r32(cx, r + 8) & 0x1ff) << 4;
    w16(cx, b + bucket + 0x120b6, count);
    xb::f271fd0(cx, b, u32::from(count), cost as u32).await;
    true
}

/// `2715a0` (`eax` the path state `b`): one request's search. The record count is cleared, the open count is 1, the
/// bucket table (`+0x120b6`, 4096 words) is -1, and the best (`+0x90`) is none with `+0x94` and `+0x98` the largest float.
/// With a first record (`2713f0`) the loop runs (`271630`) and a request it answers is the state's answer. Otherwise
/// the retry counter (`+0x70`) is 0x20 when it was 0 and counts up from there, back to 0 after 0x20; the answer is false.
pub async fn f2715a0(cx: &mut AiCx<'_>, b: u32) -> bool {
    w16(cx, b + 0xae, 0);
    w16(cx, b + 0x110b0, 1);
    for i in 0..0x1000 {
        w16(cx, b + 0x120b6 + 2 * i, 0xffff);
    }
    w16(cx, b + 0x90, 0xffff);
    wf(cx, b + 0x94, FLT_MAX);
    wf(cx, b + 0x98, FLT_MAX);
    if f2713f0(cx, b).await && f271630(cx, b).await {
        return true;
    }
    let tries = r16(cx, b + 0x70);
    if tries == 0 {
        w16(cx, b + 0x70, 0x20);
    } else {
        let tries = tries.wrapping_add(1);
        w16(cx, b + 0x70, tries);
        if tries as i16 > 0x20 {
            w16(cx, b + 0x70, 0);
        }
    }
    false
}

/// `cvttss2si`: toward zero, `0x80000000` (the indefinite) for a NaN or a value outside the `i32` range.
fn cvtt(v: f32) -> i32 {
    if v.is_nan() || v >= 2_147_483_648.0 || v < -2_147_483_648.0 { i32::MIN } else { v as i32 }
}

/// `[0x44541c]`: `16.0`, the squared length under which an edge's point is not moved towards the goal.
const SHORT_EDGE: f32 = 16.0;
/// `[0x45df88]`: `0.09`, the squared distance within which a record at the same sector is the same place.
const SAME_PLACE_BITS: u32 = 0x3db8_51ec;
/// `[0x45dbf0]`: `5.0`.
const FIVE: f32 = 5.0;
/// `[0x45dbbc]`: `0.5`.
const HALF: f32 = 0.5;
/// `[0x45dc0c]`: `2.0`.
const TWO: f32 = 2.0;
/// `[0x45dc5c]`: `0.2`, the least clearance.
const LEAST_CLEARANCE: f32 = 0.2;
/// `[0x45dbc0]`: `1.0`.
const ONE: f32 = 1.0;

/// `271630` (`[esp+4]` the path state `b`; `ret 4`): the search. The open list (`+0x110b0`, a heap of a record's number
/// and cost word, from `+0x110b2`) gives its cheapest record `R` until it holds none, the goal's sector is reached, or
/// the cheapest cannot beat the best (`+0x94`, `+0x98`) found. `272020` lists the ways out of `R`; an edge is dropped
/// when it only goes back where `R` came from, is not open (`+0` of its flags), is shut to a record that took a shut
/// way (bit 12), is one of the state's `+0x70` refused edges (`+0x74` and `+0x78`), has a shut gate (`1fa6b0`, when the
/// state's `+4` is 0), or is short against the clearance (twice it, `b`'s `+0` held to 0.2). Otherwise the edge's
/// point `M` is its middle, or with a goal and a long edge the point on the edge nearest the goal, held a clearance
/// from its ends. The cost is the distance from `R`'s point to `M` plus `R`'s `+0x30` (and, with an extra goal at
/// `+0x28`, `272810`'s scaling), and the record's integer cost is ten times it plus the distance to the goal; one
/// of `0x7fff` or more drops the edge. The record is found in the sector's hash (`+0x120b6`, probed from the sector's
/// low nine bits times 8, wrapping at 4096), or added (at most `0x400` records), or, for a record already there,
/// improved when its cost is lower and it is still open; and it is put on the open list or moved up it. A record
/// that is nearer the goal than the best is the state's best. The answer is true when there is no goal, else when the
/// limit (`+0x6c`) is not under the best.
pub async fn f271630(cx: &mut AiCx<'_>, b: u32) -> bool {
    let c = {
        let least = rf(cx, b);
        if LEAST_CLEARANCE > least { LEAST_CLEARANCE } else { least }
    };
    let d = rf(cx, b + 0x4c);
    loop {
        if r16(cx, b + 0x110b0) as i16 <= 1 {
            break;
        }
        let r_idx = r16(cx, b + 0x110b6);
        let rec = record_at(b, r_idx);
        w16(cx, rec + 0x40, 0xffff);
        let count = (r16(cx, b + 0x110b0) as i16).wrapping_sub(1);
        w16(cx, b + 0x110b0, count as u16);
        if count > 1 {
            let last = r32(cx, b.wrapping_add((i32::from(count) * 4) as u32).wrapping_add(0x110b2));
            w32(cx, b + 0x110b6, last);
            xb::f271ef0(cx, b, 1).await;
        }
        if r_idx == 0xffff {
            break;
        }
        let goal = r8(cx, b + 0x54) != 0;
        if goal {
            if r32(cx, rec + 8) == r32(cx, b + 0x68) {
                copy(cx, b + 0x9c, b + 0x58, 16);
                w16(cx, b + 0x90, r_idx);
                wf(cx, b + 0x94, 0.0);
                break;
            }
            let best = rf(cx, b + 0x94);
            let reach = (if FIVE > best { FIVE } else { best }) * COST_SCALE + rf(cx, b + 0x98);
            if rf(cx, rec + 0x38) > reach {
                break;
            }
        }
        let net = r32(cx, b + 0x8c);
        let edges = xb::f272020(cx, net, rec, b).await;
        for e in &edges {
            expand(cx, b, &Step { c, d, goal, r_idx, rec }, e).await;
        }
    }
    r8(cx, b + 0x54) == 0 || rf(cx, b + 0x6c) >= rf(cx, b + 0x94)
}

/// What the loop holds across the edges of one record.
struct Step {
    /// The clearance: the state's `+0`, at least 0.2.
    c: f32,
    /// The state's `+0x4c`: what a record of some hint kinds costs more.
    d: f32,
    goal: bool,
    /// The record `R` that is being expanded, its number and its address.
    r_idx: u16,
    rec: u32,
}

/// One edge of `272020`'s list (the body of `271630`'s inner loop, from `271760`): `e` is the entry's twelve words.
async fn expand(cx: &mut AiCx<'_>, b: u32, s: &Step, e: &[u32; 12]) {
    let (c, rec) = (s.c, s.rec);
    let (sector, flags, kind_word) = (e[0], e[1] as u16, e[2] as u16);
    let (flag_28, flag_29, flag_2a) = (e[11] as u8, (e[11] >> 8) as u8, (e[11] >> 16) as u8);
    // An edge back to where the record came from, unless either asks for it.
    if sector == r32(cx, rec + 4) && flag_2a == 0 && r8(cx, rec + 0xe) == 0 {
        return;
    }
    if flags & 1 == 0 || (r8(cx, rec + 0xc) != 0 && flags & 0x1000 != 0) {
        return;
    }
    // The refused edges: bit `k` of the state's `+0x70` makes `+0x74 + 8k` and `+0x78 + 8k` the pair that is not taken.
    let refused = r16(cx, b + 0x70) as i16;
    if refused > 0 {
        let n = r16(cx, b + 0x72) as i16;
        for k in 0..n.max(0) {
            let slot = b + 0x74 + 8 * k as u32;
            if i32::from(refused) as u32 & (1u32 << (k & 31)) != 0 && kind_word == r16(cx, slot) && e[3] == r32(cx, slot + 4) {
                return;
            }
        }
    }
    if r8(cx, b + 4) == 0 && flags & 2 != 0 {
        let net = r32(cx, b + 0x8c);
        let at = r32(cx, net + 4).wrapping_add(sector.wrapping_mul(8));
        if xb::f1fa6b0_at(cx, net, at).await {
            return;
        }
    }
    let dir = [f32::from_bits(e[8]), f32::from_bits(e[9]), f32::from_bits(e[10])];
    let pos = [e[4], e[5], e[6], e[7]];
    let p = vec3_of(pos);
    let len2 = (dir[0] * dir[0] + dir[1] * dir[1]) + dir[2] * dir[2];
    if flag_28 != 0 && flag_29 == 0 {
        let c2 = c * TWO;
        if c2 * c2 > len2 {
            return;
        }
    }
    let mut m = [dir[0] * HALF + p[0], dir[1] * HALF + p[1], dir[2] * HALF + p[2]];
    if s.goal && len2 > SHORT_EDGE {
        let c2 = c * TWO;
        if len2 > c2 * c2 {
            let mut x = Fx::new();
            x.fld(len2);
            x.fsqrt();
            let len = x.fstp();
            let o = xb::f210be0_from(cx, pos, b + 0x58).await;
            let dot = (dir[1] * o[1] + dir[2] * o[2]) + dir[0] * o[0];
            let along = (dir[0] * dir[0] + dir[1] * dir[1]) + dir[2] * dir[2];
            let a = c / len;
            let mut t = dot / along;
            if a > t {
                t = a;
            } else {
                let u = ONE - a;
                if t > u {
                    t = u;
                }
            }
            m = [dir[0] * t + p[0], dir[1] * t + p[1], dir[2] * t + p[2]];
        }
    }
    // The sector's word is the low half of the point's last dword: the high half is what the stack held in retail.
    let m4 = [m[0].to_bits(), m[1].to_bits(), m[2].to_bits(), e[7] & 0xffff];
    let mut x = Fx::new();
    let from = point_at(cx, rec + 0x18);
    distance(cx, &mut x, from, m4).await;
    let step = x.fst();
    x.fadd(rf(cx, rec + 0x30));
    let spent = x.fstp();
    let (mut extra, held) = if r8(cx, b + 0x28) != 0 {
        let (f, away) = xb::f272810(cx, rec + 0x18, b, m4).await;
        let limit = rf(cx, rec + 0x2c);
        ((f + ONE) * step, if limit > away { away } else { limit })
    } else {
        (step, 0.0)
    };
    if s.d > 0.0 && kind_word != 0xffff {
        let i = i32::from(kind_word as i16) - 1;
        if matches!(i, 0 | 1 | 4 | 5) {
            extra += s.d;
        }
    }
    let along = rf(cx, rec + 0x34) + extra;
    let (to_goal, total) = if s.goal {
        let mut x = Fx::new();
        let goal_pt = point_at(cx, b + 0x58);
        distance(cx, &mut x, m4, goal_pt).await;
        let h = x.fst();
        x.fadd(along);
        (h, x.fstp())
    } else {
        (0.0, along)
    };
    let cost = cvtt(total * COST_SCALE);
    if cost >= 0x7fff {
        return;
    }
    if r8(cx, b + 0x45) != 0 && spent > rf(cx, b + 0x48) {
        return;
    }
    // The sector's hash: a record at the sector that is the same place, else the first empty slot.
    let mut slot = ((sector as u16) & 0x1ff) << 3;
    let mut found = r16(cx, b + 0x120b6 + 2 * u32::from(slot));
    let mut same = None;
    while found != 0xffff {
        let at = record_at(b, found);
        if r32(cx, at + 8) == sector {
            let (q, n) = (rv3(cx, at + 0x18), p);
            let (dx, dz, dy) = (q[0] - n[0], q[2] - n[2], q[1] - n[1]);
            let apart = (dx * dx + dz * dz) + dy * dy;
            if (r8(cx, at + 0xe) == 0 && flag_2a == 0) || !(apart > f32::from_bits(SAME_PLACE_BITS)) {
                same = Some((found, at));
                break;
            }
        }
        slot = (slot + 1) & 0xfff;
        found = r16(cx, b + 0x120b6 + 2 * u32::from(slot));
    }
    let idx = match same {
        Some((idx, at)) => {
            // A record there is improved only while it is open and costs more.
            if cost >= i32::from(r16(cx, at + 0x3c) as i16) || r16(cx, at + 0x40) == 0xffff {
                return;
            }
            idx
        }
        None => {
            let count = r16(cx, b + 0xae);
            if count as i16 >= 0x400 {
                return;
            }
            w16(cx, b + 0xae, count.wrapping_add(1));
            w16(cx, b + 0x120b6 + 2 * u32::from(slot), count);
            w16(cx, record_at(b, count) + 0x40, 0xffff);
            count
        }
    };
    if idx == 0xffff {
        return;
    }
    let n = record_at(b, idx);
    w16(cx, n + 2, s.r_idx);
    let parent_sector = r32(cx, rec + 8);
    w32(cx, n + 4, parent_sector);
    w32(cx, n + 8, sector);
    for (i, v) in m4.into_iter().enumerate() {
        w32(cx, n + 0x18 + 4 * i as u32, v);
    }
    w16(cx, n + 0x3c, cost as u16);
    wf(cx, n + 0x28, step);
    wf(cx, n + 0x2c, held);
    wf(cx, n + 0x30, spent);
    wf(cx, n + 0x34, along);
    wf(cx, n + 0x38, total);
    w8(cx, n + 0xc, (flags >> 12 & 1) as u8);
    w8(cx, n + 0xd, u8::from(flags & 0x3c0 != 0));
    w8(cx, n + 0xe, flag_2a);
    w32(cx, n + 0x10, e[2]);
    w32(cx, n + 0x14, e[3]);
    // The path's length so far: one more step, two for the kinds that turn a corner.
    let before = r16(cx, rec + 0x3e);
    let two = match i32::from(kind_word as i16) - 1 {
        0 | 4 | 5 => true,
        1 => {
            let table = r32(cx, b + 0x8c);
            let hints = r32(cx, table + 0x3c);
            r16(cx, hints.wrapping_add(e[3].wrapping_mul(20)).wrapping_add(0xa)) == 0
        }
        _ => false,
    };
    w16(cx, n + 0x3e, before.wrapping_add(if two { 2 } else { 1 }));
    let position = r16(cx, n + 0x40);
    if position == 0xffff {
        let open = r16(cx, b + 0x110b0);
        if (open as i16) < 0x400 {
            w16(cx, b + 0x110b0, open.wrapping_add(1));
            let at = b.wrapping_add((i32::from(open as i16) * 4) as u32);
            w16(cx, at + 0x110b2, idx);
            w16(cx, at + 0x110b4, cost as u16);
            xb::f271e50(cx, b, open).await;
        }
    } else {
        w16(cx, b.wrapping_add((i32::from(position as i16) * 4) as u32) + 0x110b4, cost as u16);
        xb::f271e50(cx, b, position).await;
    }
    if s.goal && rf(cx, b + 0x6c) > 0.0 && rf(cx, b + 0x94) > to_goal {
        copy(cx, b + 0x9c, n + 0x18, 16);
        w16(cx, b + 0x90, idx);
        wf(cx, b + 0x94, to_goal);
        wf(cx, b + 0x98, total);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use sim_world::{Rng, Tick};

    use super::*;
    use crate::cx::{Game, Objects, Players};
    use crate::entry::{Args, Reg, Ret};
    use crate::nav::Nav;
    use crate::store::Ai;
    use crate::tags::AiTags;
    use crate::x::{Host, HostFuture, Stores};

    const STATE: u32 = 0x0460_0000;
    const BSP: u32 = 0x0461_0000;
    const ELEMENT: u32 = 0x0461_1000;
    const SECTORS: u32 = 0x0461_2000;
    const OUT: u32 = 0x0462_0000;

    type Answer = Box<dyn FnMut(u32, &mut Args) -> Ret + Send>;

    /// Guest memory as bytes, and the calls that left the island (answered by `answer`).
    struct Probe {
        mem: BTreeMap<u32, u8>,
        calls: Vec<(u32, Args)>,
        answer: Answer,
    }

    impl Probe {
        fn new() -> Self {
            Self { mem: BTreeMap::new(), calls: Vec::new(), answer: Box::new(|_: u32, _: &mut Args| Ret::none()) }
        }
        fn u16(&self, at: u32) -> u16 {
            u16::from_le_bytes([self.mem.get(&at).copied().unwrap_or(0), self.mem.get(&(at + 1)).copied().unwrap_or(0)])
        }
        fn u32(&self, at: u32) -> u32 {
            u32::from(self.u16(at)) | u32::from(self.u16(at + 2)) << 16
        }
        fn f32(&self, at: u32) -> f32 {
            f32::from_bits(self.u32(at))
        }
        fn put(&mut self, at: u32, bytes: &[u8]) {
            for (i, b) in bytes.iter().enumerate() {
                self.mem.insert(at + i as u32, *b);
            }
        }
        fn put32(&mut self, at: u32, v: u32) {
            self.put(at, &v.to_le_bytes());
        }
        fn put16(&mut self, at: u32, v: u16) {
            self.put(at, &v.to_le_bytes());
        }
        fn putf(&mut self, at: u32, v: f32) {
            self.put32(at, v.to_bits());
        }
        /// The level: a bsp that holds an element of `sectors` sectors, whose flags are `flags`.
        fn level(&mut self, sectors: u32, flags: u16) {
            self.put32(0x004e_0348, BSP);
            self.put32(BSP + 0xc4, 1);
            self.put32(BSP + 0xc8, ELEMENT);
            self.put32(ELEMENT, sectors);
            self.put32(ELEMENT + 4, SECTORS);
            for i in 0..sectors {
                self.put16(SECTORS + 8 * i, flags);
            }
        }
        /// A path state over that element with a start in sector 0 and an empty hash.
        fn state(&mut self) {
            self.level(1, 0x1000);
            self.put32(STATE + 0x8c, ELEMENT);
            self.putf(STATE + 0x1c, 1.0);
            self.putf(STATE, 0.3);
            self.putf(STATE + 0x14, 1.0);
            self.putf(STATE + 0x18, 2.0);
            self.put16(STATE + 0x14 + 0xc, 0xffff);
            for i in 0..4096 {
                self.put16(STATE + 0x120b6 + 2 * i, 0xffff);
            }
        }
    }

    impl Host for Probe {
        fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
            self.calls.push((addr, args.clone()));
            let ret = (self.answer)(addr, args);
            Box::pin(async move { ret })
        }

        fn read_mem(&mut self, addr: u32, out: &mut [u8]) {
            for (i, b) in out.iter_mut().enumerate() {
                *b = self.mem.get(&(addr + i as u32)).copied().unwrap_or(0);
            }
        }

        fn write_mem(&mut self, addr: u32, bytes: &[u8]) {
            self.put(addr, bytes);
        }
    }

    /// Runs `$body` (which may `.await`) with `$cx` an `AiCx` over the probe `$p`.
    macro_rules! run {
        ($p:expr, $cx:ident, $body:expr) => {{
            let mut ai = Ai::new();
            let mut objects = Objects::default();
            let players = Players::default();
            let game = Game::default();
            let nav = Nav::default();
            let tags = AiTags::default();
            let mut rng = Rng::new(1);
            let mut $cx = AiCx {
                ai: &mut ai,
                objects: &mut objects,
                players: &players,
                game: &game,
                rng: &mut rng,
                tick: Tick::new(100, 30),
                tags: &tags,
                nav: &nav,
                host: &mut $p,
            };
            crate::path::block_on(async { $body })
        }};
    }

    #[test]
    fn the_goal_is_copied_with_its_word_and_limit() {
        let mut p = Probe::new();
        for i in 0..4 {
            p.put32(OUT + 4 * i, 0x70 + i);
        }
        run!(p, cx, f2713c0(&mut cx, OUT, STATE, 0x99, 12.5));
        assert_eq!(p.mem[&(STATE + 0x54)], 1);
        assert_eq!([p.u32(STATE + 0x58), p.u32(STATE + 0x5c), p.u32(STATE + 0x60), p.u32(STATE + 0x64)], [0x70, 0x71, 0x72, 0x73]);
        assert_eq!(p.u32(STATE + 0x68), 0x99);
        assert_eq!(p.f32(STATE + 0x6c), 12.5);
    }

    #[test]
    fn a_reset_with_no_constraint_or_movement_clears_them() {
        let mut p = Probe::new();
        p.level(1, 0);
        p.put32(STATE + 0x70, 0xffff_ffff);
        p.put32(STATE + 0x140b8, 0xffff_ffff);
        p.put32(STATE + 0x140b8 + 24, 0xffff_ffff);
        p.put16(STATE + 0x14188, 5);
        for i in 0..20 {
            p.put32(OUT + 4 * i, 0x1000 + i);
        }
        run!(p, cx, f271300(&mut cx, STATE, 0, 0, OUT, 0x5555));
        assert_eq!(p.u16(STATE + 0x70), 0);
        assert_eq!(p.u16(STATE + 0x72), 0);
        assert_eq!(p.u32(STATE + 0x140b8), 0);
        assert_eq!(p.u32(STATE + 0x140b8 + 24), 0);
        assert_eq!(p.u16(STATE + 0x14188), 0);
        assert_eq!(p.u32(STATE + 0x8c), ELEMENT);
        assert_eq!(p.u32(STATE), 0x1000);
        assert_eq!(p.u32(STATE + 0x4c), 0x1013);
        assert_eq!(p.u32(STATE + 0x50), 0x5555);
        assert_eq!(p.u16(STATE + 0x90), 0xffff);
    }

    #[test]
    fn a_reset_copies_the_constraint_and_the_movement_words() {
        let mut p = Probe::new();
        p.level(0, 0);
        for i in 0..7 {
            p.put32(OUT + 4 * i, 0x2000 + i);
            p.put32(OUT + 0x100 + 4 * i, 0x3000 + i);
        }
        run!(p, cx, f271300(&mut cx, STATE, OUT, OUT + 0x100, OUT + 0x200, 0));
        assert_eq!(p.u32(STATE + 0x70 + 24), 0x2006);
        assert_eq!(p.u32(STATE + 0x140b8 + 24), 0x3006);
        assert_eq!(p.u32(STATE + 0x8c), ELEMENT);
    }

    #[test]
    fn the_first_record_is_refused_without_an_element_or_a_sector() {
        let mut p = Probe::new();
        p.state();
        p.put32(STATE + 0x8c, 0);
        assert!(!run!(p, cx, f2713f0(&mut cx, STATE).await));
        p.put32(STATE + 0x8c, ELEMENT);
        p.put32(STATE + 0x24, 1);
        assert!(!run!(p, cx, f2713f0(&mut cx, STATE).await));
        p.put32(STATE + 0x24, u32::MAX);
        assert!(!run!(p, cx, f2713f0(&mut cx, STATE).await));
        p.put32(STATE + 0x24, 0);
        p.putf(STATE + 0x1c, -1000.0);
        assert!(!run!(p, cx, f2713f0(&mut cx, STATE).await));
        assert!(p.calls.is_empty());
    }

    #[test]
    fn the_first_record_with_no_goal() {
        let mut p = Probe::new();
        p.state();
        p.level(1, 0x1000 | 0x40);
        p.put16(STATE + 0x90, 0xffff);
        assert!(run!(p, cx, f2713f0(&mut cx, STATE).await));
        let r = STATE + 0xb0;
        assert_eq!(p.u16(STATE + 0xae), 1);
        assert_eq!(p.u16(r + 2), 0xffff);
        assert_eq!(p.u32(r + 4), u32::MAX);
        assert_eq!(p.u32(r + 8), 0);
        assert_eq!(p.f32(r + 0x18), 1.0);
        assert_eq!(p.f32(r + 0x1c), 2.0);
        assert_eq!(p.f32(r + 0x2c), f32::MAX);
        assert_eq!(p.f32(r + 0x38), 0.0);
        assert_eq!(p.u16(r + 0x3c), 0);
        assert_eq!(p.mem[&(r + 0xc)], 1);
        assert_eq!(p.mem[&(r + 0xd)], 1);
        assert_eq!(p.mem[&(r + 0xe)], 0);
        assert_eq!(p.u16(r + 0x10), 0xffff);
        assert_eq!(p.u32(r + 0x14), u32::MAX);
        // Its sector's bucket, and the open list; no goal, so no best.
        assert_eq!(p.u16(STATE + 0x120b6), 0);
        assert_eq!(p.u16(STATE + 0x90), 0xffff);
        assert_eq!(p.calls.len(), 1);
        let (addr, args) = &p.calls[0];
        assert_eq!((*addr, args.reg(Reg::Eax), args.stack(0), args.stack(1)), (0x271fd0, STATE, 0, 0));
    }

    #[test]
    fn the_retry_counter_starts_counts_and_wraps() {
        let mut p = Probe::new();
        p.state();
        p.put32(STATE + 0x8c, 0);
        for (before, after) in [(0u16, 0x20u16), (5, 6), (0x1f, 0x20), (0x20, 0), (0x21, 0)] {
            p.put16(STATE + 0x70, before);
            p.put16(STATE + 0xae, 9);
            assert!(!run!(p, cx, f2715a0(&mut cx, STATE).await));
            assert_eq!(p.u16(STATE + 0x70), after);
        }
        assert_eq!(p.u16(STATE + 0xae), 0);
        assert_eq!(p.u16(STATE + 0x110b0), 1);
        assert_eq!(p.u16(STATE + 0x120b6), 0xffff);
        assert_eq!(p.u16(STATE + 0x120b6 + 2 * 4095), 0xffff);
        assert_eq!(p.f32(STATE + 0x94), f32::MAX);
        assert_eq!(p.f32(STATE + 0x98), f32::MAX);
    }

    #[test]
    fn a_state_with_a_goal_in_the_popped_sector_is_done() {
        let mut p = Probe::new();
        p.state();
        p.put(STATE + 0x54, &[1]);
        p.put32(STATE + 0x68, 0x41);
        p.putf(STATE + 0x6c, 500.0);
        for i in 0..4 {
            p.put32(STATE + 0x58 + 4 * i, 0x50 + i);
        }
        p.put32(STATE + 0xb0 + 8, 0x41);
        p.put16(STATE + 0x110b0, 2);
        p.put16(STATE + 0x110b6, 0);
        assert!(run!(p, cx, f271630(&mut cx, STATE).await));
        assert_eq!(p.u16(STATE + 0x90), 0);
        assert_eq!(p.f32(STATE + 0x94), 0.0);
        assert_eq!(p.u32(STATE + 0x9c + 12), 0x53);
        assert_eq!(p.u16(STATE + 0x110b0), 1);
        assert_eq!(p.u16(STATE + 0xb0 + 0x40), 0xffff);
        assert!(p.calls.is_empty());
    }

    #[test]
    fn a_limit_under_the_best_is_no_answer() {
        let mut p = Probe::new();
        p.state();
        p.put(STATE + 0x54, &[1]);
        p.putf(STATE + 0x6c, 1.0);
        p.putf(STATE + 0x94, 3.0);
        assert!(!run!(p, cx, f271630(&mut cx, STATE).await));
        p.putf(STATE + 0x6c, 3.0);
        assert!(run!(p, cx, f271630(&mut cx, STATE).await));
    }

    #[test]
    fn an_edge_makes_a_record_and_opens_it() {
        let mut p = Probe::new();
        p.state();
        // The record to expand: at sector 0x10, the point (0, 0, 0), no cost yet; the open list holds it.
        let r = STATE + 0xb0;
        p.put32(r + 8, 0x10);
        p.put32(r + 4, u32::MAX);
        p.put16(r + 0x18 + 0xc, 0xffff);
        p.put16(STATE + 0x110b0, 2);
        p.put16(STATE + 0x110b6, 0);
        p.put16(STATE + 0xae, 1);
        p.put16(STATE + 0x120b6 + 2 * (0x10 << 3), 0);
        let mut first = true;
        p.answer = Box::new(move |addr: u32, args: &mut Args| {
            if addr == 0x272020 {
                if !std::mem::take(&mut first) {
                    return Ret::eax(0);
                }
                let e = &mut args.mem[0].as_mut().expect("a block").words[..12];
                e[0] = 0x50;
                e[1] = 1;
                e[2] = 3;
                e[3] = 9;
                e[4] = 1.0f32.to_bits();
                e[5] = 0.0f32.to_bits();
                e[6] = 0.0f32.to_bits();
                e[7] = 0xffff;
                e[8] = 2.0f32.to_bits();
                e[9] = 0.0f32.to_bits();
                e[10] = 0.0f32.to_bits();
                e[11] = 0;
                return Ret::eax(1);
            }
            Ret::none()
        });
        assert!(run!(p, cx, f271630(&mut cx, STATE).await));
        // The new record: the edge's middle, 2 units from the record, 20 tenths.
        let n = STATE + 0xb0 + 0x44;
        assert_eq!(p.u16(STATE + 0xae), 2);
        assert_eq!(p.u16(n + 2), 0);
        assert_eq!(p.u32(n + 4), 0x10);
        assert_eq!(p.u32(n + 8), 0x50);
        assert_eq!(p.f32(n + 0x18), 2.0);
        assert_eq!(p.f32(n + 0x28), 2.0);
        assert_eq!(p.f32(n + 0x30), 2.0);
        assert_eq!(p.f32(n + 0x34), 2.0);
        assert_eq!(p.f32(n + 0x38), 2.0);
        assert_eq!(p.u16(n + 0x3c), 20);
        assert_eq!(p.u16(n + 0x3e), 1);
        assert_eq!(p.u32(n + 0x10), 3);
        assert_eq!(p.u32(n + 0x14), 9);
        assert_eq!(p.u16(STATE + 0x120b6 + 2 * (0x50 << 3)), 1);
        // The open list took it at position 1 (the count was 1 after the pop), sifted it up, and the loop popped it.
        let up = p.calls.iter().find(|(a, _)| *a == 0x271e50).expect("sifted up");
        assert_eq!(up.1.reg(Reg::Edx), 1);
        assert_eq!(p.u16(STATE + 0x110b6), 1);
        assert_eq!(p.u16(STATE + 0x110b8), 20);
        assert_eq!(p.u16(STATE + 0x110b0), 1);
    }

    #[test]
    fn an_edge_back_to_the_parent_sector_is_dropped() {
        let mut p = Probe::new();
        p.state();
        let r = STATE + 0xb0;
        p.put32(r + 8, 0x10);
        p.put32(r + 4, 0x50);
        p.put16(STATE + 0x110b0, 2);
        p.put16(STATE + 0x110b6, 0);
        p.answer = Box::new(|addr: u32, args: &mut Args| {
            if addr == 0x272020 {
                let e = &mut args.mem[0].as_mut().expect("a block").words[..12];
                e[0] = 0x50;
                e[1] = 1;
                return Ret::eax(1);
            }
            Ret::none()
        });
        assert!(run!(p, cx, f271630(&mut cx, STATE).await));
        assert_eq!(p.u16(STATE + 0xae), 0);
    }

    #[test]
    fn no_record_for_the_key_leaves_the_largest_cost() {
        let mut p = Probe::new();
        p.state();
        p.answer = Box::new(|addr: u32, _: &mut Args| if addr == 0x272700 { Ret::eax(0xffff) } else { Ret::none() });
        let (near, dir) = (OUT + 0x10, OUT + 0x20);
        p.put32(dir, 0xdead_beef);
        let ok = run!(p, cx, f270750(&mut cx, OUT + 0x40, 0x41, STATE, OUT, near, dir).await);
        assert!(!ok);
        assert_eq!(p.f32(OUT), f32::MAX);
        assert_eq!(p.f32(near), f32::MAX);
        assert_eq!([p.u32(dir), p.u32(dir + 4), p.u32(dir + 8)], [0, 0, 0]);
    }

    #[test]
    fn the_cost_is_the_distance_plus_the_records_own() {
        let mut p = Probe::new();
        p.state();
        let r = STATE + 0xb0;
        p.putf(r + 0x18, 1.0);
        p.putf(r + 0x30, 0.5);
        p.put16(r + 0x18 + 0xc, 0xffff);
        p.put16(OUT + 0x40 + 0xc, 0xffff);
        p.putf(OUT + 0x40, 4.0);
        p.answer = Box::new(|addr: u32, _: &mut Args| if addr == 0x272700 { Ret::eax(0) } else { Ret::none() });
        let ok = run!(p, cx, f270750(&mut cx, OUT + 0x40, 0x41, STATE, OUT, 0, 0).await);
        assert!(ok);
        assert_eq!(p.f32(OUT), 3.5);
    }
}
