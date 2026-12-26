//! Path build, second half (lane 13): the path state's setup and its search loop, `270750` to `271630`
//! (docs/engine/sim-ai/ai-boundary.md, "Lanes for B", row 13; the region is described in [`super::search`]).
//! `270930` and `270d90` are [`super::head`]'s.
//!
//! The path state `b` (docs/engine/sim-ai/path-state.md) is the guest's block: its header is read and written where
//! it is, as [`super::head`] does. Its records (0x44 bytes from `+0xb0`, `+0xae` counts them), its open list
//! (`+0x110b0`) and its hash of sectors (`+0x120b6`) go through [`super::state`], which keeps them in the block at
//! retail's limits and in Rust past them.
//!
//! | Guest | Here | What it does |
//! |---|---|---|
//! | `270750` | [`path_state_estimated_distance`] | the best record for a key: its cost, the distance to the goal, and the direction to take |
//! | `271300` | [`path_state_new`] | the state's reset for a new request |
//! | `2713c0` | [`path_state_destination`] | the goal and its limit |
//! | `2713f0` | [`path_state_begin`] | the first record, from the start's sector |
//! | `2715a0` | [`path_state_find`] | the search of one request: first record, loop, and the retry counter |
//! | `271630` | [`path_state_traverse`] | the search loop: the cheapest record, its edges, and the records they make |
//! | `272700` | [`super::state::path_node_from_hash_table`] | the state's record at a sector, from the hash |
//! | `272740` | [`closest_point_to_attractor`] | the point of a way the extra goal is measured from |
//!
//! `2715a0`, `271630` and `270750` are entries that replace the guest's bodies (`replaces_guest`): their lifted
//! callers (`2715a0`: `1adff0`, `1b3fd0`, `1b99d0`, `1c0b80`, `1c2130`, `1f8a70`; `270750`: `1b3fd0`, `1b99d0`,
//! `1c0b80`) run these. `271630` has no caller but `2715a0`. `27084e` is the padding inside `270750` that the census
//! takes for a function: it has no port.
//!
//! The x87 sequences run on [`Fx`], one instruction at a time. `210970` leaves its distance in `st0` at 53
//! bits, and its callers here add to it before they round, so [`distance`] is that function's body over [`Fx`]
//! (a `Ret` carries an `f32`).

// A comparison written `!(a > b)` is retail's `comiss; jbe`: a NaN takes the branch.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::gm::{copy, r8, r16, r32, rf, rv3, w8, w16, w32, wf};
use super::state::{self as st, NONE};
use crate::cx::AiCx;
use crate::entry::{Args, Entry, Port, Reg, Ret, RetKind, Sig};
use crate::fp;
use crate::fx::{Fx, jbe};
use crate::x::{self, path_build as xb};

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x270750, "path::build2::path_state_estimated_distance"),
    (0x271300, "path::build2::path_state_new"),
    (0x2713c0, "path::build2::path_state_destination"),
    (0x2713f0, "path::build2::path_state_begin"),
    (0x2715a0, "path::build2::path_state_find"),
    (0x271630, "path::build2::path_state_traverse"),
    (0x272700, "path::state::path_node_from_hash_table"),
    (0x272740, "path::build2::closest_point_to_attractor"),
];

type EntryFuture<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>>;

/// Functions of this module called from outside the AI. They read and write the path state and call out to the
/// guest for the level; none reads the AI's tags.
pub const ENTRIES: &[Entry] = &[
    Entry::new(0x2715a0, Sig::new(&[Reg::Eax], 0, RetKind::Al), thunk_path_state_find).replaces_guest().reads_no_tags(),
    Entry::new(0x271630, Sig::new(&[], 1, RetKind::Al), thunk_path_state_traverse).replaces_guest().reads_no_tags(),
    Entry::new(0x270750, Sig::new(&[Reg::Eax, Reg::Edx, Reg::Ecx], 3, RetKind::Al), thunk_path_state_estimated_distance)
        .replaces_guest()
        .reads_no_tags(),
    Entry::new(0x272700, Sig::new(&[Reg::Edx, Reg::Esi], 0, RetKind::Eax), thunk_path_node_from_hash_table).replaces_guest().reads_no_tags(),
];

/// `2715a0`.
fn thunk_path_state_find<'a>(cx: &'a mut AiCx<'_>, a: &'a Args) -> EntryFuture<'a> {
    Box::pin(async move { Ret::al(path_state_find(cx, a.eax()).await) })
}

/// `271630`.
fn thunk_path_state_traverse<'a>(cx: &'a mut AiCx<'_>, a: &'a Args) -> EntryFuture<'a> {
    Box::pin(async move { Ret::al(path_state_traverse(cx, a.stack(0)).await) })
}

/// `270750`.
fn thunk_path_state_estimated_distance<'a>(cx: &'a mut AiCx<'_>, a: &'a Args) -> EntryFuture<'a> {
    Box::pin(async move { Ret::al(path_state_estimated_distance(cx, a.eax(), a.edx(), a.ecx(), a.stack(0), a.stack(1), a.stack(2)).await) })
}

/// `272700`.
fn thunk_path_node_from_hash_table<'a>(cx: &'a mut AiCx<'_>, a: &'a Args) -> EntryFuture<'a> {
    Box::pin(async move { Ret::eax(u32::from(st::path_node_from_hash_table(cx, a.edx(), a.esi()))) })
}

/// `[0x44aed4]`: the largest `f32`, the cost of nothing.
pub(crate) const FLT_MAX: f32 = f32::MAX;
/// `[0x44ae88]`: `0.8`, the cost along the way a direction is taken from.
const REACH: f32 = 0.8;
/// `[0x45dc00]`: `10.0`, what a distance is scaled by for a record's integer cost.
const COST_SCALE: f32 = 10.0;
/// `[0x45df28]`: `-1000.0`, what the start's `+0x1c` must be above.
const LEAST: f32 = -1000.0;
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
        let p = x::game::ai_point_get_position(cx, a).await;
        let q = x::game::ai_point_get_position(cx, b).await;
        let (dz, dy, dx) = (q[2] - p[2], q[1] - p[1], q[0] - p[0]);
        (dz * dz + dy * dy) + dx * dx
    };
    x.fld(sum);
    x.fsqrt();
}

fn vec3_of(p: [u32; 4]) -> [f32; 3] {
    [f32::from_bits(p[0]), f32::from_bits(p[1]), f32::from_bits(p[2])]
}

/// `272740`: the point of the segment from `start` to `end` that `270750` measures the extra goal `near` from. Its place
/// along the segment is `(start - near) . way / |way|^2`, retail's sign. A place outside the segment, on either side, is
/// `end`, and a segment with no length is its start.
pub fn closest_point_to_attractor(start: [f32; 3], end: [f32; 3], near: [f32; 3]) -> [f32; 3] {
    let way = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
    let length2 = (way[0] * way[0] + way[1] * way[1]) + way[2] * way[2];
    if !(length2 > 0.0) {
        return start;
    }
    let dot = ((start[1] - near[1]) * way[1] + (start[2] - near[2]) * way[2]) + (start[0] - near[0]) * way[0];
    let t = dot / length2;
    if 0.0 > t || t > ONE {
        return end;
    }
    [way[0] * t + start[0], way[1] * t + start[1], way[2] * t + start[2]]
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
pub async fn path_state_estimated_distance(cx: &mut AiCx<'_>, p: u32, key: u32, b: u32, out_cost: u32, out_near: u32, out_dir: u32) -> bool {
    let index = st::find(cx, b, key);
    if index == NONE {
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
    let mut x = Fx::new();
    let (here, there) = (st::point_of(cx, b, index), point_at(cx, p));
    distance(cx, &mut x, here, there).await;
    x.fadd(st::rf_of(cx, b, index, 0x30));
    let cost = x.fstp();
    let near = if r8(cx, b + 0x28) != 0 {
        let pa = st::point_of(cx, b, index);
        let pb = point_at(cx, p);
        let from = x::game::ai_point_get_position(cx, pa).await;
        let to = x::game::ai_point_get_position(cx, pb).await;
        let c = rv3(cx, b + 0x2c);
        let q = closest_point_to_attractor(from, to, c);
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
        let limit = st::rf_of(cx, b, index, 0x2c);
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
    let mut before = NONE;
    let mut at = index;
    loop {
        st::set_back(cx, b, at, before);
        before = at;
        at = st::parent(cx, b, at);
        if at == NONE {
            break;
        }
    }
    // `before` is the last record, never none here (the chain starts at a record that was found). The walk stops at
    // `p` (`None`) or at the point of a record.
    let mut along = 0.0f32;
    let mut at = before;
    let mut last = before;
    let target = loop {
        if !(REACH > along) {
            break if at == NONE { None } else { Some(last) };
        }
        last = at;
        along += st::rf_of(cx, b, last, 0x28);
        at = st::back(cx, b, last);
        if at == NONE {
            break None;
        }
    };
    let target = match target {
        None => p,
        Some(r) => st::stage(cx, b, r, 0) + 0x18,
    };
    xb::ai_vector_from_points3d(cx, out_dir, b + 0x14, target).await;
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
pub fn path_state_new(cx: &mut AiCx<'_>, b: u32, constraint: u32, movement: u32, request: u32, cache: u32) {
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
pub fn path_state_destination(cx: &mut AiCx<'_>, goal: u32, b: u32, word: u32, limit: f32) {
    w8(cx, b + 0x54, 1);
    copy(cx, b + 0x58, goal, 16);
    w32(cx, b + 0x68, word);
    wf(cx, b + 0x6c, limit);
}

/// `2713f0` (`esi` the path state `b`): the first record, for the start's sector (`+0x24`) of the state's element
/// (`+0x8c`). False when there is no element, the sector is outside it, or the start's `+0x1c` is not above `-1000`;
/// and when there is a goal, when its distance (ten times it, truncated) is `0x7fff` or more (`Limits::path_cost`). The record is the next
/// of the list (`+0xae` counts them): no parent (`+2` and `+4` are -1), the sector at `+8`, the start's point at `+0x18`,
/// the cost `+0x28` and `+0x30` and `+0x34` zero, `+0x2c` the largest float, the distance at `+0x38`, the integer cost at
/// `+0x3c`, the sector's flags (bit 12 at `+0xc`, any of `0x3c0` at `+0xd`), and `+0x10` and `+0x14` -1. With a goal it is
/// also the state's best (`+0x90`, with the start's point at `+0x9c` and the distance at `+0x94` and `+0x98`). It is put
/// in the sector's bucket (`+0x120b6`, by the sector's low nine bits) and on the open list (`271fd0`).
pub async fn path_state_begin(cx: &mut AiCx<'_>, b: u32) -> bool {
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
    let shape = st::shape(cx);
    let (away, cost) = if goal {
        let mut x = Fx::new();
        let (a, g) = (point_at(cx, b + 0x14), point_at(cx, b + 0x58));
        distance(cx, &mut x, a, g).await;
        let away = x.fst();
        x.fmul(COST_SCALE);
        let cost = x.ftol();
        if cost >= shape.cost {
            crate::stats::note_cost_drop();
            return false;
        }
        (away, cost)
    } else {
        (0.0, 0)
    };
    let flags_at = r32(cx, element + 4).wrapping_add(sector.wrapping_mul(8));
    let count = st::count(cx, b);
    st::set_count(cx, b, count.wrapping_add(1));
    st::set_parent(cx, b, count, NONE);
    st::w32_of(cx, b, count, 4, u32::MAX);
    st::w32_of(cx, b, count, 8, sector);
    for k in 0..4 {
        let v = r32(cx, b + 0x14 + 4 * k);
        st::w32_of(cx, b, count, 0x18 + 4 * k, v);
    }
    st::wf_of(cx, b, count, 0x28, 0.0);
    st::wf_of(cx, b, count, 0x30, 0.0);
    st::wf_of(cx, b, count, 0x2c, FLT_MAX);
    st::wf_of(cx, b, count, 0x34, 0.0);
    st::wf_of(cx, b, count, 0x38, away);
    st::set_cost(cx, b, count, cost);
    st::w16_of(cx, b, count, 0x3e, 0);
    let flags = r16(cx, flags_at);
    st::w8_of(cx, b, count, 0xc, (flags >> 12 & 1) as u8);
    st::w8_of(cx, b, count, 0xe, 0);
    st::w8_of(cx, b, count, 0xd, u8::from(flags & 0x3c0 != 0));
    st::w16_of(cx, b, count, 0x10, 0xffff);
    st::w32_of(cx, b, count, 0x14, u32::MAX);
    if goal {
        copy(cx, b + 0x9c, b + 0x14, 16);
        w16(cx, b + 0x90, st::word_of_index(count));
        wf(cx, b + 0x94, away);
        wf(cx, b + 0x98, away);
    }
    // The table was just cleared: the record takes its sector's first slot, unprobed.
    let at_sector = st::r32_of(cx, b, count, 8);
    st::hash_set(cx, b, shape.bucket(at_sector), count);
    st::push(cx, b, count, cost);
    true
}

/// `2715a0` (`eax` the path state `b`): one request's search. The record count is cleared, the open count is 1, the
/// sector hash (`+0x120b6`, 4096 words at retail's limits) is none, and the best (`+0x90`) is none with `+0x94` and `+0x98` the largest float.
/// With a first record (`2713f0`) the loop runs (`271630`) and a request it answers is the state's answer. Otherwise
/// the retry counter (`+0x70`) is 0x20 when it was 0 and counts up from there, back to 0 after 0x20; the answer is false.
pub async fn path_state_find(cx: &mut AiCx<'_>, b: u32) -> bool {
    st::set_count(cx, b, 0);
    st::set_open_count(cx, b, 1);
    st::hash_clear(cx, b);
    w16(cx, b + 0x90, 0xffff);
    wf(cx, b + 0x94, FLT_MAX);
    wf(cx, b + 0x98, FLT_MAX);
    let answered = path_state_begin(cx, b).await && path_state_traverse(cx, b).await;
    let made = st::count(cx, b);
    crate::stats::note_state_search(made);
    if answered {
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
/// of `0x7fff` or more (`Limits::path_cost`) drops the edge. The record is found in the sector's hash (`+0x120b6`, probed from the sector's
/// low nine bits times 8, wrapping at 4096), or added (at most `0x400` records, `Limits::path_records`), or, for a record already there,
/// improved when its cost is lower and it is still open; and it is put on the open list or moved up it. A record
/// that is nearer the goal than the best is the state's best. The answer is true when there is no goal, else when the
/// limit (`+0x6c`) is not under the best.
pub async fn path_state_traverse(cx: &mut AiCx<'_>, b: u32) -> bool {
    let c = {
        let least = rf(cx, b);
        if LEAST_CLEARANCE > least { LEAST_CLEARANCE } else { least }
    };
    let d = rf(cx, b + 0x4c);
    loop {
        if st::open_count(cx, b) <= 1 {
            break;
        }
        let (r_idx, _) = st::open_entry(cx, b, 1);
        st::set_open_at(cx, b, r_idx, NONE);
        let count = st::open_count(cx, b).wrapping_sub(1);
        st::set_open_count(cx, b, count);
        if count > 1 {
            let (node, key) = st::open_entry(cx, b, count);
            st::set_open_entry(cx, b, 1, node, key);
            st::sift_down(cx, b, 1);
        }
        if r_idx == NONE {
            break;
        }
        let goal = r8(cx, b + 0x54) != 0;
        if goal {
            if st::r32_of(cx, b, r_idx, 8) == r32(cx, b + 0x68) {
                copy(cx, b + 0x9c, b + 0x58, 16);
                w16(cx, b + 0x90, st::word_of_index(r_idx));
                wf(cx, b + 0x94, 0.0);
                break;
            }
            let best = rf(cx, b + 0x94);
            let reach = (if FIVE > best { FIVE } else { best }) * COST_SCALE + rf(cx, b + 0x98);
            if st::rf_of(cx, b, r_idx, 0x38) > reach {
                break;
            }
        }
        let net = r32(cx, b + 0x8c);
        // `272020` reads the record through its address: the guest's record, or a wide record lent to the block.
        let rec = st::stage(cx, b, r_idx, 0);
        let edges = xb::build_path_links_for_sector(cx, net, rec, b).await;
        for e in &edges {
            expand(cx, b, &Step { c, d, goal, r_idx }, e).await;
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
    /// The record `R` that is being expanded.
    r_idx: u32,
}

/// One edge of `272020`'s list (the body of `271630`'s inner loop, from `271760`): `e` is the entry's twelve words.
async fn expand(cx: &mut AiCx<'_>, b: u32, s: &Step, e: &[u32; 12]) {
    let (c, r) = (s.c, s.r_idx);
    let (sector, flags, kind_word) = (e[0], e[1] as u16, e[2] as u16);
    let (flag_28, flag_29, flag_2a) = (e[11] as u8, (e[11] >> 8) as u8, (e[11] >> 16) as u8);
    // An edge back to where the record came from, unless either asks for it.
    if sector == st::r32_of(cx, b, r, 4) && flag_2a == 0 && st::r8_of(cx, b, r, 0xe) == 0 {
        return;
    }
    if flags & 1 == 0 || (st::r8_of(cx, b, r, 0xc) != 0 && flags & 0x1000 != 0) {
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
    let from = st::point_of(cx, b, r);
    distance(cx, &mut x, from, m4).await;
    let step = x.fst();
    x.fadd(st::rf_of(cx, b, r, 0x30));
    let spent = x.fstp();
    let (mut extra, held) = if r8(cx, b + 0x28) != 0 {
        // `272810` reads the record's point through its address.
        let from_at = st::stage(cx, b, r, 0) + 0x18;
        let (f, away) = xb::path_attractor_weight(cx, from_at, b, m4).await;
        let limit = st::rf_of(cx, b, r, 0x2c);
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
    let along = st::rf_of(cx, b, r, 0x34) + extra;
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
    let shape = st::shape(cx);
    let cost = cvtt(total * COST_SCALE);
    if cost >= shape.cost {
        crate::stats::note_cost_drop();
        return;
    }
    if r8(cx, b + 0x45) != 0 && spent > rf(cx, b + 0x48) {
        return;
    }
    // The sector's hash: a record at the sector that is the same place, else the first empty slot. At most one probe
    // a slot: retail would spin on a full table, which its record count keeps from happening.
    let mut slot = shape.bucket(sector & 0xffff);
    let mut found = st::hash_get(cx, b, slot);
    let mut same = None;
    let mut probes = 1;
    while found != NONE {
        if st::r32_of(cx, b, found, 8) == sector {
            let (q, n) = (st::rv3_of(cx, b, found, 0x18), p);
            let (dx, dz, dy) = (q[0] - n[0], q[2] - n[2], q[1] - n[1]);
            let apart = (dx * dx + dz * dz) + dy * dy;
            if (st::r8_of(cx, b, found, 0xe) == 0 && flag_2a == 0) || !(apart > f32::from_bits(SAME_PLACE_BITS)) {
                same = Some(found);
                break;
            }
        }
        if probes >= shape.hash {
            crate::gap!((), "path state's hash full", 0x271630u32);
            return;
        }
        probes += 1;
        slot = (slot + 1) & (shape.hash - 1);
        found = st::hash_get(cx, b, slot);
    }
    let idx = match same {
        Some(idx) => {
            // A record there is improved only while it is open and costs more.
            if cost >= st::cost(cx, b, idx) || st::open_at(cx, b, idx) == NONE {
                return;
            }
            idx
        }
        None => {
            let count = st::count(cx, b);
            if count >= shape.records {
                crate::stats::note_full_records();
                return;
            }
            st::set_count(cx, b, count + 1);
            st::hash_set(cx, b, slot, count);
            st::set_open_at(cx, b, count, NONE);
            count
        }
    };
    if idx == NONE {
        return;
    }
    if cost >= st::RETAIL_COST {
        crate::stats::note_past_retail_cost();
    }
    st::set_parent(cx, b, idx, r);
    let parent_sector = st::r32_of(cx, b, r, 8);
    st::w32_of(cx, b, idx, 4, parent_sector);
    st::w32_of(cx, b, idx, 8, sector);
    for (i, v) in m4.into_iter().enumerate() {
        st::w32_of(cx, b, idx, 0x18 + 4 * i as u32, v);
    }
    st::set_cost(cx, b, idx, cost);
    st::wf_of(cx, b, idx, 0x28, step);
    st::wf_of(cx, b, idx, 0x2c, held);
    st::wf_of(cx, b, idx, 0x30, spent);
    st::wf_of(cx, b, idx, 0x34, along);
    st::wf_of(cx, b, idx, 0x38, total);
    st::w8_of(cx, b, idx, 0xc, (flags >> 12 & 1) as u8);
    st::w8_of(cx, b, idx, 0xd, u8::from(flags & 0x3c0 != 0));
    st::w8_of(cx, b, idx, 0xe, flag_2a);
    st::w32_of(cx, b, idx, 0x10, e[2]);
    st::w32_of(cx, b, idx, 0x14, e[3]);
    // The path's length so far: one more step, two for the kinds that turn a corner.
    let before = st::r16_of(cx, b, r, 0x3e);
    let two = match i32::from(kind_word as i16) - 1 {
        0 | 4 | 5 => true,
        1 => {
            let table = r32(cx, b + 0x8c);
            let hints = r32(cx, table + 0x3c);
            r16(cx, hints.wrapping_add(e[3].wrapping_mul(20)).wrapping_add(0xa)) == 0
        }
        _ => false,
    };
    st::w16_of(cx, b, idx, 0x3e, before.wrapping_add(if two { 2 } else { 1 }));
    // Onto the open list (`271fd0`'s body, inline in retail), or up it from where the record is.
    let position = st::open_at(cx, b, idx);
    if position == NONE {
        st::push(cx, b, idx, cost);
    } else {
        st::set_open_key(cx, b, position as i32, cost);
        st::sift_up(cx, b, position as i32);
    }
    if s.goal && rf(cx, b + 0x6c) > 0.0 && rf(cx, b + 0x94) > to_goal {
        for k in 0..4 {
            let v = st::r32_of(cx, b, idx, 0x18 + 4 * k);
            w32(cx, b + 0x9c + 4 * k, v);
        }
        w16(cx, b + 0x90, st::word_of_index(idx));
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
    use crate::entry::{Args, Ret};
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
        run!(p, cx, path_state_destination(&mut cx, OUT, STATE, 0x99, 12.5));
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
        run!(p, cx, path_state_new(&mut cx, STATE, 0, 0, OUT, 0x5555));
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
        run!(p, cx, path_state_new(&mut cx, STATE, OUT, OUT + 0x100, OUT + 0x200, 0));
        assert_eq!(p.u32(STATE + 0x70 + 24), 0x2006);
        assert_eq!(p.u32(STATE + 0x140b8 + 24), 0x3006);
        assert_eq!(p.u32(STATE + 0x8c), ELEMENT);
    }

    #[test]
    fn the_first_record_is_refused_without_an_element_or_a_sector() {
        let mut p = Probe::new();
        p.state();
        p.put32(STATE + 0x8c, 0);
        assert!(!run!(p, cx, path_state_begin(&mut cx, STATE).await));
        p.put32(STATE + 0x8c, ELEMENT);
        p.put32(STATE + 0x24, 1);
        assert!(!run!(p, cx, path_state_begin(&mut cx, STATE).await));
        p.put32(STATE + 0x24, u32::MAX);
        assert!(!run!(p, cx, path_state_begin(&mut cx, STATE).await));
        p.put32(STATE + 0x24, 0);
        p.putf(STATE + 0x1c, -1000.0);
        assert!(!run!(p, cx, path_state_begin(&mut cx, STATE).await));
        assert!(p.calls.is_empty());
    }

    #[test]
    fn the_first_record_with_no_goal() {
        let mut p = Probe::new();
        p.state();
        p.level(1, 0x1000 | 0x40);
        p.put16(STATE + 0x90, 0xffff);
        assert!(run!(p, cx, path_state_begin(&mut cx, STATE).await));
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
        assert!(p.calls.is_empty(), "the open list is the port's");
        assert_eq!(p.u16(STATE + 0x110b0), 1, "the record joined the open list");
    }

    #[test]
    fn the_retry_counter_starts_counts_and_wraps() {
        let mut p = Probe::new();
        p.state();
        p.put32(STATE + 0x8c, 0);
        for (before, after) in [(0u16, 0x20u16), (5, 6), (0x1f, 0x20), (0x20, 0), (0x21, 0)] {
            p.put16(STATE + 0x70, before);
            p.put16(STATE + 0xae, 9);
            assert!(!run!(p, cx, path_state_find(&mut cx, STATE).await));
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
        assert!(run!(p, cx, path_state_traverse(&mut cx, STATE).await));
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
        assert!(!run!(p, cx, path_state_traverse(&mut cx, STATE).await));
        p.putf(STATE + 0x6c, 3.0);
        assert!(run!(p, cx, path_state_traverse(&mut cx, STATE).await));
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
        assert!(run!(p, cx, path_state_traverse(&mut cx, STATE).await));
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
        assert!(!p.calls.iter().any(|(a, _)| *a == 0x271e50), "the sift is the port's");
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
        assert!(run!(p, cx, path_state_traverse(&mut cx, STATE).await));
        assert_eq!(p.u16(STATE + 0xae), 0);
    }

    #[test]
    fn no_record_for_the_key_leaves_the_largest_cost() {
        let mut p = Probe::new();
        p.state();
        let (near, dir) = (OUT + 0x10, OUT + 0x20);
        p.put32(dir, 0xdead_beef);
        let ok = run!(p, cx, path_state_estimated_distance(&mut cx, OUT + 0x40, 0x41, STATE, OUT, near, dir).await);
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
        // Record 0 is the state's at sector 0x41: its slot is the sector's low nine bits times 8.
        p.put32(r + 8, 0x41);
        p.put16(STATE + 0x120b6 + 2 * (0x41 << 3), 0);
        let ok = run!(p, cx, path_state_estimated_distance(&mut cx, OUT + 0x40, 0x41, STATE, OUT, 0, 0).await);
        assert!(ok);
        assert_eq!(p.f32(OUT), 3.5);
        assert!(p.calls.is_empty(), "the record is found by the port");
    }
}
