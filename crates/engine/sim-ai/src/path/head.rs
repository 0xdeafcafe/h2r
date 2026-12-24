//! The head of the path request (lane 3): `270930` and the three functions only it reaches, `270d90`,
//! `26f3f0` and `270400` (docs/engine/sim-ai/ai-port-plan.md, "Lane 3"; the region is described in
//! [`super::search`]).
//!
//! `270930` is an actor's path request: from the path state `b` (the goal at `+0x58`, the state byte at
//! `+0x54`) it builds the legs the actor has walked towards the goal (`270d90`), smooths them
//! ([`super::smooth::smooth`]), asks the route search ([`super::route::plan`]) for the way the smoothed
//! waypoints take, and leaves the answer in the caller's block.
//!
//! | Guest | Here | What it does |
//! |---|---|---|
//! | `270930` | [`path_state_build_path`] | the request: legs, smoothing, route, the answer block |
//! | `270d90` | [`build_raw_path`] | the state's records into legs (waypoints), and the pairs it keeps |
//! | `26f3f0` | [`user_hint_get_maneuver_point`] | one hint's corner geometry: where a leg ends and the next begins |
//! | `270400` | [`ai_hint_find_root_entry_point`] | a ray from an actor's frame to the level, when the hint asks the actor |
//!
//! The state, the pathfinding element and the actor are the guest's data: the island reads and
//! writes them where they are ([`super::gm`]), as retail does. A buffer retail keeps on its stack (the
//! legs, the pairs, the smoothed waypoints) is a Rust value, and the two pad words of its 28-byte
//! records are zero where retail leaves what the stack held.
//!
//! A leg index of 0 makes retail write the record before the legs buffer, which is the last slot of `270930`'s
//! smoothed-waypoint buffer, filled before it is read: those writes are dropped here. A negative leg index is a
//! named gap: the record makes no leg and the legs are incomplete.
//!
//! The counts of the smoothing and the route search come from the store's [`crate::Limits`]
//! (`path_nodes`, `path_open`, `path_waypoints`, `path_reach`). The search's nodes and open list are Rust
//! values, so any count holds; the waypoints are written to the answer block, which holds
//! [`ANSWER_WAYPOINTS`], and a limit past that is a named gap held at 4.

use super::gm::{actor_at, copy, r8, r16, r32, rf, rv3, w8, w16, w32, wf};
use super::region::{NetData, Region, context_of, request_of};
use super::route::{Context, Route, RouteLimits, Waypoint, plan};
use super::smooth::{SmoothLimits, SmoothRequest, Smoothed, World, smooth};
use crate::cx::AiCx;
use super::refs::{Located, ai_distance3d};
use crate::fp;
use super::state::{self as st, NONE};
use crate::x::{self, path as xp};

/// `[0x45dc5c]`: `0.2`.
const FIFTH: f32 = 0.2;
/// `[0x45dbcc]`: `-1.0`.
const MINUS_ONE: f32 = -1.0;
/// `[0x45dc0c]`: `2.0`.
const TWO: f32 = 2.0;
/// `[0x45dce8]`: `1.2`, what the clearance is scaled by for the edge tests.
const EDGE_SCALE: f32 = 1.2;
/// `[0x45e370]`: `1600.0`, the squared distance past which the legs are cut short.
const FAR_SQUARED: f32 = 1600.0;
/// The waypoints the answer block holds: four of 28 bytes at `+0x30`, up to the blocker's tag at `+0xa0`, their
/// count the byte `+0x2d`.
pub const ANSWER_WAYPOINTS: usize = 4;

/// The store's limits with the waypoints held to what the answer block holds (a named gap past it).
fn answer_limits(l: &crate::Limits) -> crate::Limits {
    if l.path_waypoints > ANSWER_WAYPOINTS {
        crate::gap!((), "path waypoints past the answer block's 4", 0x270930u32);
        return crate::Limits { path_waypoints: ANSWER_WAYPOINTS, ..*l };
    }
    *l
}

/// A waypoint as retail's 28 bytes (the two pad words zero).
fn waypoint_bytes(w: &Waypoint) -> [u8; 0x1c] {
    let mut b = [0u8; 0x1c];
    b[0..2].copy_from_slice(&w.flags.to_le_bytes());
    b[2..4].copy_from_slice(&w.kind.to_le_bytes());
    b[4..8].copy_from_slice(&w.tag.to_le_bytes());
    b[8..10].copy_from_slice(&w.extra.to_le_bytes());
    for (i, v) in w.point.iter().enumerate() {
        b[0xc + i * 4..0x10 + i * 4].copy_from_slice(&v.to_bits().to_le_bytes());
    }
    b[0x18..0x1a].copy_from_slice(&w.sector.to_le_bytes());
    b
}

/// What `26f3f0` leaves for the leg before the hint's record (`O` at `+0xc`, the second tag at `+4` of its 28 bytes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HintOut {
    /// `O`'s three dwords, as the bits they are.
    pub point: [u32; 3],
    /// `O + 0xc`.
    pub sector: u16,
    /// The second tag.
    pub tag: u32,
}

/// What `26f3f0` is called with (in the order of its stack, after the registers).
#[derive(Clone, Copy, Debug)]
pub struct HintCall {
    /// `eax`: the pathfinding element.
    pub net: u32,
    /// `ecx`: the hint's number.
    pub hint: u32,
    /// `edi`: the 16-byte point it writes, in the guest.
    pub a: u32,
    /// Stack 0: the actor's handle, -1 for none.
    pub handle: u32,
    /// Stack 1: the path state.
    pub state: u32,
    /// Stack 2: the 16-byte point the next record holds, in the guest.
    pub at: u32,
    /// Stack 3: a tag, and stack 4 the guest word it is written back to.
    pub tag: u32,
    pub tag_at: u32,
}

/// `270400` (`eax` the actor's handle or -1, `ecx` the point `p1`, `edx` an out vector `o1`; stack: the words `a` and
/// `b`, the point `p2`, the out point `o3`, a second out vector `o2` and the out word `o5`; `al`): with an actor, its
/// frame for `p1` (`270240`) and, when the caller wants the ray's end (`o3`) or the sector it ends in (`o5`), the cast
/// along the frame (`26d100`); without, the cast along `p2`. Its one caller, `26f3f0`, passes no `o1` and no `o2`.
pub async fn ai_hint_find_root_entry_point(cx: &mut AiCx<'_>, handle: u32, p1: [f32; 3], a: u32, b: u32, p2: [f32; 3], o3: u32, o5: u32) -> bool {
    let up = r32(cx, 0x0046_87b0);
    let origin = if handle != u32::MAX {
        let actor = actor_at(cx, handle);
        let unit = r32(cx, actor + 0x18);
        // `270240` is asked with `esi` the origin `p2` and the point `p1`.
        let Some(l) = super::build::f270240_at(cx, a, b, p2, unit, p1).await else {
            return false;
        };
        [l[10], l[11], l[12]]
    } else {
        p2.map(f32::to_bits)
    };
    if o3 != 0 || o5 != 0 {
        let sector = xp::f26d100(cx, up, o3, origin).await;
        if o5 != 0 {
            w32(cx, o5, sector);
        }
    }
    true
}

/// `26f3f0`: where a hint puts the end of the leg before its record and the start of the next. `A` and the tag word are in
/// the guest's records and are written there; `O` and the second tag are the leg's slot, returned. `None` is `al`
/// clear (nothing was written).
///
/// The hint's kind (`+0`) picks the geometry: 1 and 6 are a point along each of two edges (lines between two vertices
/// of the hint's), 2 and 5 ask the actor's ray (`270400`), and 2 falls back to a trace (`26c590`) where 5 falls
/// back to the point itself; the others leave it.
pub async fn user_hint_get_maneuver_point(cx: &mut AiCx<'_>, c: &HintCall) -> Option<HintOut> {
    let hints = r32(cx, c.net + 0x3c);
    let h = hints.wrapping_add(c.hint.wrapping_mul(20));
    let kind = i32::from(r16(cx, h) as i16) - 1;
    let a = c.a;
    let in_sector = |cx: &mut AiCx<'_>| r16(cx, c.at + 0xc);
    let verts = r32(cx, c.net + 0x2c);
    let vertex = |w: u16| verts.wrapping_add(u32::from(w) * 12);
    match kind {
        0 | 5 => {
            if c.at == 0 {
                return None;
            }
            let words = [r16(cx, h + 4), r16(cx, h + 6), r16(cx, h + 8), r16(cx, h + 0xa)];
            if words.contains(&0xffff) {
                return None;
            }
            let [v4, v6, v8, va] = words.map(vertex);
            let (p4, p6, p8, pa) = (rv3(cx, v4), rv3(cx, v6), rv3(cx, v8), rv3(cx, va));
            let out = |cx: &mut AiCx<'_>, o: [u32; 3]| HintOut {
                point: o,
                sector: r16(cx, h + 0x12),
                tag: u32::from(r16(cx, h + 0xe)),
            };
            let mut d1 = [p6[0] - p4[0], p6[1] - p4[1], p6[2] - p4[2]];
            let len1 = fp::normalise3(&mut d1);
            let mut d2 = [0.0f32; 3];
            let mut len2 = 0.0f32;
            if len1 > 0.0 {
                d2 = [pa[0] - p8[0], pa[1] - p8[1], pa[2] - p8[2]];
                len2 = fp::normalise3(&mut d2);
            }
            if !(len1 > 0.0 && len2 > 0.0) {
                for (i, v) in p4.into_iter().enumerate() {
                    wf(cx, a + 4 * i as u32, v);
                }
                let s = in_sector(cx);
                w16(cx, a + 0xc, s);
                w32(cx, c.tag_at, c.tag);
                return Some(out(cx, p8.map(f32::to_bits)));
            }
            let inp = rv3(cx, c.at);
            let along = (inp[1] * d1[1] + inp[2] * d1[2]) + inp[0] * d1[0];
            let base = (d1[1] * p4[1] + p4[2] * d1[2]) + p4[0] * d1[0];
            let clearance = rf(cx, c.state);
            let margin = clearance * TWO;
            let inverse = 1.0f32 / len1;
            let mut s = (along - base) * inverse;
            if len1 > margin {
                let m = inverse * clearance;
                if m > s {
                    s = m;
                } else {
                    let rest = 1.0f32 - m;
                    if s > rest {
                        s = rest;
                    }
                }
            } else {
                s = 0.5;
            }
            let (u, w) = (s * len1, s * len2);
            for i in 0..3 {
                wf(cx, a + 4 * i as u32, d1[i] * u + p4[i]);
            }
            let o = [d2[0] * w + p8[0], d2[1] * w + p8[1], d2[2] * w + p8[2]];
            let sector = in_sector(cx);
            w16(cx, a + 0xc, sector);
            w32(cx, c.tag_at, c.tag);
            Some(out(cx, o.map(f32::to_bits)))
        }
        1 => {
            let (v8, v6) = (vertex(r16(cx, h + 8)), vertex(r16(cx, h + 6)));
            let sector = in_sector(cx);
            let (p8, p6) = (rv3(cx, v8), rv3(cx, v6));
            // The second tag is the tag itself, written before the ray is asked for.
            if !ai_hint_find_root_entry_point(cx, c.handle, p8, 0x0500_00cb, 0x0600_00cc, p6, a, c.tag_at).await {
                let world = r32(cx, c.state + 0x8c);
                let (_, record) = xp::f26c590_at(cx, c.tag, world, v6, u32::MAX, v8, FIFTH, 0).await;
                for (i, v) in record.point.into_iter().enumerate() {
                    wf(cx, a + 4 * i as u32, v);
                }
                w16(cx, a + 0xc, sector);
                w32(cx, c.tag_at, record.aux);
            }
            Some(HintOut { point: p6.map(f32::to_bits), sector, tag: c.tag })
        }
        4 => {
            let (v8, va) = (vertex(r16(cx, h + 8)), vertex(r16(cx, h + 0xa)));
            let (p8, pa) = (rv3(cx, v8), rv3(cx, va));
            let sector = in_sector(cx);
            let out = HintOut { point: p8.map(f32::to_bits), sector, tag: u32::from(r16(cx, h + 4)) };
            let scaled = pa.map(|v| v * MINUS_ONE);
            if c.handle != u32::MAX && ai_hint_find_root_entry_point(cx, c.handle, scaled, 0x0500_0534, 0x0500_0049, p8, a, c.tag_at).await {
                return Some(out);
            }
            for (i, v) in rv3(cx, c.at).into_iter().enumerate() {
                wf(cx, a + 4 * i as u32, v);
            }
            let dword = r32(cx, c.at + 0xc);
            w32(cx, a + 0xc, dword);
            w32(cx, c.tag_at, c.tag);
            Some(out)
        }
        _ => None,
    }
}

/// What `270d90` leaves.
#[derive(Clone, Debug)]
pub struct Legs {
    /// The legs' waypoints: the buffer's first `cap` entries.
    pub waypoints: Vec<Waypoint>,
    /// `ax`: how many legs there are.
    pub count: i16,
    /// The byte `&complete` is given: cleared when a leg is cut short.
    pub complete: bool,
    /// The pairs of a record's `+0x10` and `+0x14` words it keeps.
    pub pairs: Vec<[u32; 2]>,
}

/// `270d90` (`ebx` the path state `b`; stack: the actor's handle, the answer block `r`, the first record's number, the
/// number of legs the buffer holds, the legs buffer, a pointer to the `complete` byte, a pointer to the pairs' count, the
/// pairs' array and how many it holds): the records from `first` along their `+2` links make legs: a leg is the
/// stretch ending in a record of kind -1, 1, 2, 5 or 6, its waypoint the record's tag and the point the previous record
/// ended at (the answer block's `+4` for the first). A record of kind 1, 2, 5 or 6 asks `26f3f0` for the corner. Then the
/// legs are walked once more: each leg's edge (a link of the pathfinding element) is projected to put its waypoint at the
/// point of the edge nearest the actor, and a leg further than 40 units from the actor's start ends the list there.
pub async fn build_raw_path(cx: &mut AiCx<'_>, b: u32, handle: u32, r: u32, first: i16, cap: i16, max_pairs: i16) -> Legs {
    let first_leg = st::r16_of(cx, b, st::index_of_word(first as u16), 0x3e) as i16;
    let count = (i32::from(first_leg) + 1).min(i32::from(cap)) as i16;
    let slots = cap.max(0) as usize;
    let fresh = Waypoint { flags: -1, kind: 0, extra: -1, ..Waypoint::default() };
    let mut w = vec![fresh; slots.max(count.max(0) as usize)];
    let mut v = vec![-1i32; w.len()];
    let mut n: i16 = 0;
    let mut pairs: Vec<[u32; 2]> = Vec::new();
    let mut complete = true;
    let net = r32(cx, b + 0x8c);
    if first != -1 {
        let mut cur = first;
        let (mut prev_index, mut prev_rec) = (-1i16, 0u32);
        loop {
            let rec = st::index_of_word(cur as u16);
            let kind = st::r16_of(cx, b, rec, 0x10);
            if (pairs.len() as i16) < max_pairs {
                // A record of kind -1 is a link: it is kept when the link's byte `+4` has its top bit.
                let push = if kind == 0xffff {
                    let link = st::r32_of(cx, b, rec, 0x14) as i32;
                    link >= 0 && link < r32(cx, net + 8) as i32 && {
                        let links = r32(cx, net + 0xc);
                        r8(cx, links.wrapping_add((link as u32) << 4) + 4) >> 7 & 1 != 0
                    }
                } else {
                    true
                };
                if push {
                    let pair = [st::r32_of(cx, b, rec, 0x10), st::r32_of(cx, b, rec, 0x14)];
                    pairs.push(pair);
                }
            }
            let leg = st::r16_of(cx, b, rec, 0x3e) as i16;
            if leg >= cap {
                complete = false;
            } else if leg < 0 {
                // Retail writes the record before the legs buffer: a named gap, the record skipped.
                crate::gap!((), "path record names a negative leg", 0x270d90u32);
                complete = false;
            } else {
                if n == 0 {
                    n = leg.wrapping_add(1);
                }
                let leg = leg as usize;
                w[leg].tag = st::r32_of(cx, b, rec, 8);
                if prev_index == -1 {
                    w[leg].point = rv3(cx, r + 4);
                    w[leg].sector = r16(cx, r + 0x10) as i16;
                } else {
                    w[leg].point = st::rv3_of(cx, b, prev_rec, 0x18);
                    w[leg].sector = st::r16_of(cx, b, prev_rec, 0x24) as i16;
                }
                if prev_index != -1 && st::r16_of(cx, b, prev_rec, 0x10) == 0xffff {
                    v[leg] = st::r32_of(cx, b, prev_rec, 0x14) as i32;
                }
                let index = st::r32_of(cx, b, rec, 0x14);
                // The flag byte the link test sets is cleared before it is read again, so only a kind-2 hint
                // whose word `+0xa` is clear asks for the corner without being of a kind that does.
                let hint_is_open = kind == 2 && {
                    let hints = r32(cx, net + 0x3c);
                    r16(cx, hints.wrapping_add(index.wrapping_mul(20)) + 0xa) == 0
                };
                let asks = matches!(kind, 1 | 5 | 6) || hint_is_open;
                if asks || kind == 2 {
                    // The leg before this one ends at this record: its kind and index, and the corner.
                    if leg > 0 {
                        w[leg - 1].flags = kind as i16;
                        w[leg - 1].extra = index as u16 as i16;
                    }
                    if asks {
                        let next = st::parent(cx, b, rec);
                        let tag = st::r32_of(cx, b, next, 8);
                        // `26f3f0` writes the record's point and the next one's tag through their addresses, and passes them
                        // on to the guest: the guest's records, or wide records lent to the block's first two slots.
                        let (at_rec, at_next) = (st::stage(cx, b, rec, 0), st::stage(cx, b, next, 1));
                        let call = HintCall {
                            net,
                            hint: index,
                            a: at_rec + 0x18,
                            handle,
                            state: b,
                            at: at_next + 0x18,
                            tag,
                            tag_at: at_next + 8,
                        };
                        let out = user_hint_get_maneuver_point(cx, &call).await;
                        st::unstage(cx, b, rec, 0);
                        st::unstage(cx, b, next, 1);
                        if let (Some(out), true) = (out, leg > 0) {
                            let slot = &mut w[leg - 1];
                            slot.point = out.point.map(f32::from_bits);
                            slot.sector = out.sector as i16;
                            slot.tag = out.tag;
                        }
                    }
                }
            }
            let next = st::parent(cx, b, rec);
            prev_index = cur;
            prev_rec = rec;
            cur = st::word_of_index(next) as i16;
            if next == NONE {
                break;
            }
        }
    }
    let scale = rf(cx, b) * EDGE_SCALE;
    let start = rv3(cx, b + 0x14);
    let start_sector = r16(cx, b + 0x20);
    let mut j: i32 = 0;
    if n > 0 {
        loop {
            let index = v[j as usize];
            if index >= 0 && index < r32(cx, net + 8) as i32 && index != 0xffff {
                let from = if j as i16 > 0 { w[j as usize - 1].point } else { start };
                let links = r32(cx, net + 0xc);
                let link = links.wrapping_add((index as u32) << 4);
                let (v1, v2) = (r16(cx, link), r16(cx, link + 2));
                if v1 != 0xffff && v2 != 0xffff {
                    let verts = r32(cx, net + 0x2c);
                    let s = rv3(cx, verts.wrapping_add(u32::from(v1) * 12));
                    let e = rv3(cx, verts.wrapping_add(u32::from(v2) * 12));
                    let mut d = [e[0] - s[0], e[1] - s[1], e[2] - s[2]];
                    let q = [from[0] - s[0], from[1] - s[1], from[2] - s[2]];
                    let len = fp::normalise3(&mut d);
                    if len > scale * TWO {
                        let mut t = (q[2] * d[2] + q[1] * d[1]) + q[0] * d[0];
                        if scale > t {
                            t = scale;
                        } else {
                            let limit = len - scale;
                            if t > limit {
                                t = limit;
                            }
                        }
                        let at = &mut w[j as usize];
                        at.point = [d[0] * t + s[0], d[1] * t + s[1], d[2] * t + s[2]];
                    }
                }
                let point = w[j as usize].point;
                let sector = w[j as usize].sector;
                let diff = if start_sector as i16 == sector {
                    [point[0] - start[0], point[1] - start[1], point[2] - start[2]]
                } else {
                    let a = match start_sector {
                        0xffff => None,
                        s => x::path::ai_reference_frame_transform_point(cx, s as i16, start).await,
                    }
                    .unwrap_or(start);
                    let bb = match sector as u16 {
                        0xffff => None,
                        s => x::path::ai_reference_frame_transform_point(cx, s as i16, point).await,
                    }
                    .unwrap_or(point);
                    [bb[0] - a[0], bb[1] - a[1], bb[2] - a[2]]
                };
                let sum = (diff[2] * diff[2] + diff[1] * diff[1]) + diff[0] * diff[0];
                if sum > FAR_SQUARED && (j as i16) < n - 1 {
                    n = j as i16 + 1;
                    complete = false;
                }
            }
            j += 1;
            if (j as i16) >= n {
                break;
            }
        }
    }
    Legs { waypoints: w.into_iter().take(slots).collect(), count: n, complete, pairs }
}

/// The point of four words at `at` in the guest (three floats, the sector word at `+0xc`), as `210970` reads it.
fn located(cx: &mut AiCx<'_>, at: u32) -> Located {
    Located { point: rv3(cx, at), sector: r16(cx, at + 0xc) as i16 }
}

/// `270930` (`eax` the path state, stack: the actor's handle or -1 and the answer block; `al`): the actor's path request.
/// The block's `+0` is the found byte (and the answer), `+4` the first waypoint's point and `+0x14` its tag, `+0x18` the
/// distance to the goal, `+0x1c` the start, `+0x2c` the byte `reached`, `+0x2d` how many waypoints, `+0x30` the waypoints
/// (28 bytes each), `+0xa0` the tag of the first disc the route crossed and `+0xa4` its code, `+0xa6` whether a disc was
/// near the goal, `+0xa8` a retry counter that wraps above 32, and `+0xac` the pairs the legs kept.
///
/// With no state byte (`+0x54`) or no record to start from the block is left as it is. The request's cache (`+0x50`) is a
/// named gap: a request that has one is planned as if it had none.
pub async fn path_state_build_path(cx: &mut AiCx<'_>, b: u32, handle: u32, out: u32) -> bool {
    let actor = (handle != u32::MAX).then(|| actor_at(cx, handle));
    w8(cx, out, 0);
    copy(cx, out + 0xa8, b + 0x70, 28);
    w8(cx, out + 0xa6, 0);
    let done = |cx: &mut AiCx<'_>| r8(cx, out) != 0;
    if r8(cx, b + 0x54) == 0 {
        return done(cx);
    }
    let key = r32(cx, b + 0x68);
    let found_record = st::find(cx, b, key);
    let first = if found_record != NONE {
        copy(cx, out + 4, b + 0x58, 24);
        wf(cx, out + 0x18, 0.0);
        found_record
    } else {
        if !(rf(cx, b + 0x6c) > rf(cx, b + 0x94)) {
            return done(cx);
        }
        let first = st::index_of_word(r16(cx, b + 0x90));
        copy(cx, out + 4, b + 0x9c, 16);
        let tag = st::r32_of(cx, b, first, 8);
        w32(cx, out + 0x14, tag);
        let cost = r32(cx, b + 0x94);
        w32(cx, out + 0x18, cost);
        first
    };
    if first == NONE {
        return done(cx);
    }
    let legs = build_raw_path(cx, b, handle, out, st::word_of_index(first) as i16, 0x28, 10).await;
    let segments: Vec<Waypoint> = legs.waypoints.iter().take(legs.count.max(0) as usize).copied().collect();
    let mut reached = legs.complete;
    let mut found = true;

    // The pathfinding element the smoothing and the route search walk.
    let bsp = r32(cx, 0x004e_0348);
    let element = (r32(cx, bsp + 0xc4) as i32 > 0).then(|| r32(cx, bsp + 0xc8)).filter(|&p| p != 0);
    let data = element.map(|p| NetData::read(cx, p));
    let world = element.zip(data.as_ref()).map(|(handle, d)| World { handle, net: d.net() });
    // `2c2060` hands its sweeps and traces the address of the state's refused edges (`mov edx, [ebp+8]; add edx, 0x70`),
    // which `26c590` passes to `270600` as the set: the address, not the words there.
    let filter = b + 0x70;
    let request = SmoothRequest {
        clearance: rf(cx, b),
        start: rv3(cx, b + 0x14),
        start_sector: r16(cx, b + 0x20) as i16,
        filter,
    };
    let mut smoothed = Smoothed { waypoints: Vec::new(), reached };
    let net = element.unwrap_or(0);
    let limits = answer_limits(&cx.ai.limits);
    {
        let mut region = Region { cx: &mut *cx, net };
        smooth(&mut region, world.as_ref(), &request, &segments, &SmoothLimits::of(&limits), &mut smoothed).await;
    }
    reached = smoothed.reached;
    let mut waypoints = smoothed.waypoints.clone();
    let actor_flag = actor.map(|a| r8(cx, a + 0x478)).unwrap_or(0);
    if actor.is_some() && actor_flag != 0 {
        waypoints.truncate(ANSWER_WAYPOINTS);
    } else {
        let mut by_link = r8(cx, b + 0xac) != 0;
        let counter = r16(cx, out + 0xa8) as i16;
        if !by_link && counter > 0 {
            let shift = u32::from(r8(cx, out + 0xaa)) & 31;
            let divisor = 1i32 << shift;
            let mut remainder = (i32::from(counter) / divisor) & (0x8000_0001u32 as i32);
            if remainder < 0 {
                remainder = (remainder.wrapping_sub(1) | -2).wrapping_add(1);
            }
            by_link = remainder == 1;
        }
        let mut req = request_of(cx, b);
        let ctx = Context { limits: RouteLimits::of(&limits), ..context_of(cx, handle, by_link) };
        let mut route = Route {
            waypoints: Vec::new(),
            keep: reached,
            blocker: Some(u32::MAX),
            code: 0xffff,
            near: Some(false),
        };
        found = {
            let mut region = Region { cx: &mut *cx, net };
            plan(&mut region, &ctx, &mut req, &smoothed.waypoints, &mut route).await
        };
        reached = route.keep;
        w8(cx, out + 0xa6, u8::from(route.near.unwrap_or(false)));
        waypoints = route.waypoints;
        let blocker = route.blocker.unwrap_or(u32::MAX);
        let code = u32::from(route.code);
        if found {
            w32(cx, out + 0xa0, blocker);
            w16(cx, out + 0xa4, code as u16);
            if blocker != u32::MAX && handle != u32::MAX && code as u16 == 6 {
                let time = r32(cx, 0x0051_0c54);
                let rate = r16(cx, time + 2) as i16;
                let scaled = f32::from(rate) * FIFTH;
                let frames = f64::from(scaled).round_ties_even() as i32 as u32;
                crate::behaviour::table::behavior_stimulus_register(cx, sim_world::Handle::from_raw(handle), [9, frames, 3, 1, 0x2a, 3]);
            }
        } else {
            w32(cx, out + 0xa0, u32::MAX);
            w16(cx, out + 0xa4, 0xffff);
        }
    }
    if r16(cx, out + 0xa8) == 0 {
        let pairs = &legs.pairs;
        let n = pairs.len() as i16;
        if n > 0 {
            w32(cx, out + 0xac, pairs[0][0]);
            w32(cx, out + 0xb0, pairs[0][1]);
        }
        if n > 1 {
            let last = pairs[n as usize - 1];
            w32(cx, out + 0xb4, last[0]);
            w32(cx, out + 0xb8, last[1]);
        }
        if n > 2 {
            let mid = pairs[(n / 2) as usize];
            w32(cx, out + 0xbc, mid[0]);
            w32(cx, out + 0xc0, mid[1]);
        }
        w16(cx, out + 0xaa, n.clamp(0, 3) as u16);
    }
    if !found {
        let counter = (r16(cx, out + 0xa8) as i16).wrapping_add(1);
        w16(cx, out + 0xa8, counter as u16);
        if counter > 0x20 {
            w16(cx, out + 0xa8, 0);
        }
        return done(cx);
    }
    let count = waypoints.len() as i16;
    w8(cx, out + 0x2c, u8::from(reached));
    w8(cx, out + 0x2d, count as u8);
    w8(cx, out, 1);
    w8(cx, out + 0x2e, 0);
    copy(cx, out + 0x1c, b + 0x14, 16);
    for (i, wp) in waypoints.iter().enumerate() {
        cx.mem_write(out + 0x30 + 0x1c * i as u32, &waypoint_bytes(wp));
    }
    if !reached {
        return done(cx);
    }
    let last = r8(cx, out + 0x2d) as i8;
    let goal = b + 0x58;
    if last > 0 {
        let base = out.wrapping_add((i32::from(last) * 0x1c) as u32);
        copy(cx, out + 4, base + 0x20, 16);
        let tag = r32(cx, base + 0x18);
        w32(cx, out + 0x14, tag);
    } else {
        copy(cx, out + 4, b + 0x14, 16);
        let tag = r32(cx, b + 0x24);
        w32(cx, out + 0x14, tag);
    }
    let (a, b) = (located(cx, out + 4), located(cx, goal));
    let distance = ai_distance3d(cx, a, b).await;
    wf(cx, out + 0x18, distance);
    done(cx)
}

#[cfg(test)]
mod tests {
    //! `270d90` on a hand-built state: the legs of a chain of records, the pairs it keeps, the edge projection and
    //! the cut of the far legs. A kind that asks `26f3f0` and a sector that differs from the start's need callouts
    //! and are the differential's (`tests/differential/path/search.rs`).

    use super::*;
    use crate::cx::{Game, Objects, Players};
    use crate::entry::Args;
    use crate::nav::Nav;
    use crate::store::Ai;
    use crate::tags::AiTags;
    use crate::x::{Host, HostFuture, Stores};
    use sim_world::{Rng, Tick};
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Mem(BTreeMap<u32, u8>);

    impl Host for Mem {
        fn callout<'a>(&'a mut self, addr: u32, _args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
            panic!("an unexpected callout to {addr:#x}");
        }
        fn read_mem(&mut self, addr: u32, out: &mut [u8]) {
            for (i, b) in out.iter_mut().enumerate() {
                *b = self.0.get(&(addr + i as u32)).copied().unwrap_or(0);
            }
        }
        fn write_mem(&mut self, addr: u32, bytes: &[u8]) {
            for (i, b) in bytes.iter().enumerate() {
                self.0.insert(addr + i as u32, *b);
            }
        }
    }

    const B: u32 = 0x1_0000;
    const R: u32 = 0x2_0000;
    const NET: u32 = 0x3_0000;
    const LINKS: u32 = 0x3_1000;
    const VERTS: u32 = 0x3_2000;
    const START_SECTOR: u16 = 7;

    struct Fixture {
        mem: Mem,
    }

    impl Fixture {
        /// A state with clearance 1, the start in sector 7 at the origin, and an element of `links` links whose
        /// link 0 runs from `v0` to `v1` and has its top bit set.
        fn new(links: i32, v0: [f32; 3], v1: [f32; 3]) -> Self {
            let mut f = Fixture { mem: Mem::default() };
            f.put(B, 1.0f32.to_bits());
            f.put16(B + 0x20, START_SECTOR);
            f.put(B + 0x8c, NET);
            f.put(NET + 8, links as u32);
            f.put(NET + 0xc, LINKS);
            f.put(NET + 0x2c, VERTS);
            f.put16(LINKS, 0);
            f.put16(LINKS + 2, 1);
            f.mem.write_mem(LINKS + 4, &[0x80]);
            for (i, v) in [v0, v1].into_iter().enumerate() {
                for (k, c) in v.into_iter().enumerate() {
                    f.put(VERTS + 12 * i as u32 + 4 * k as u32, c.to_bits());
                }
            }
            f.put16(R + 0x10, START_SECTOR);
            f
        }

        fn put(&mut self, at: u32, v: u32) {
            self.mem.write_mem(at, &v.to_le_bytes());
        }

        fn put16(&mut self, at: u32, v: u16) {
            self.mem.write_mem(at, &v.to_le_bytes());
        }

        /// A record: `next` (`+2`), tag (`+8`), kind (`+0x10`), index (`+0x14`), the sector its end point is in
        /// (`+0x24`) and its leg (`+0x3e`).
        fn record(&mut self, i: u32, next: u16, tag: u32, kind: u16, index: u32, leg: u16) {
            let r = B + 0xb0 + 0x44 * i;
            self.put16(r + 2, next);
            self.put(r + 8, tag);
            self.put16(r + 0x10, kind);
            self.put(r + 0x14, index);
            self.put16(r + 0x24, START_SECTOR);
            self.put16(r + 0x3e, leg);
        }

        fn legs(&mut self, first: i16, cap: i16, max_pairs: i16) -> Legs {
            let mut ai = Ai::new();
            let mut objects = Objects::default();
            let mut rng = Rng::new(1);
            let tags = AiTags::default();
            let (players, game, nav) = (Players::default(), Game::default(), Nav::default());
            let mut cx = AiCx {
                ai: &mut ai,
                objects: &mut objects,
                players: &players,
                game: &game,
                rng: &mut rng,
                tick: Tick::new(1, 30),
                tags: &tags,
                nav: &nav,
                host: &mut self.mem,
            };
            super::super::block_on(build_raw_path(&mut cx, B, u32::MAX, R, first, cap, max_pairs))
        }
    }

    #[test]
    fn no_first_record_makes_no_legs() {
        let mut f = Fixture::new(0, [0.0; 3], [0.0; 3]);
        let l = f.legs(-1, 0x28, 10);
        assert_eq!((l.count, l.complete, l.pairs.len(), l.waypoints.len()), (0, true, 0, 0x28));
        assert!(l.waypoints.iter().all(|w| w.flags == -1 && w.extra == -1));
    }

    #[test]
    fn a_link_record_makes_the_first_leg_from_the_answer_blocks_point() {
        let mut f = Fixture::new(0, [0.0; 3], [0.0; 3]);
        for (k, c) in [1.0f32, 2.0, 3.0].into_iter().enumerate() {
            f.put(R + 4 + 4 * k as u32, c.to_bits());
        }
        f.record(0, 0xffff, 0x77, 0xffff, 0, 0);
        let l = f.legs(0, 0x28, 10);
        assert_eq!((l.count, l.complete), (1, true));
        assert_eq!((l.waypoints[0].tag, l.waypoints[0].point, l.waypoints[0].sector), (0x77, [1.0, 2.0, 3.0], START_SECTOR as i16));
        // Link 0 is not below the element's link count 0: the record keeps no pair.
        assert!(l.pairs.is_empty());
    }

    #[test]
    fn a_link_with_its_top_bit_is_kept_with_the_next_non_link_record() {
        let mut f = Fixture::new(1, [0.0; 3], [100.0, 0.0, 0.0]);
        f.record(0, 1, 0x10, 0xffff, 0, 0);
        f.record(1, 0xffff, 0x20, 3, 9, 1);
        let l = f.legs(0, 0x28, 10);
        assert_eq!(l.pairs, vec![[0xffff, 0], [3, 9]]);
        assert_eq!(l.waypoints[1].tag, 0x20);
    }

    #[test]
    fn a_full_pair_list_keeps_no_more() {
        let mut f = Fixture::new(1, [0.0; 3], [100.0, 0.0, 0.0]);
        f.record(0, 1, 0x10, 3, 4, 0);
        f.record(1, 0xffff, 0x20, 3, 5, 1);
        assert_eq!(f.legs(0, 0x28, 1).pairs, vec![[3, 4]]);
    }

    #[test]
    fn a_leg_past_the_buffer_leaves_the_legs_incomplete() {
        let mut f = Fixture::new(0, [0.0; 3], [0.0; 3]);
        f.record(0, 0xffff, 0x10, 3, 0, 5);
        let l = f.legs(0, 1, 10);
        assert_eq!((l.count, l.complete), (0, false));
    }

    #[test]
    fn an_edge_puts_its_leg_at_the_clearance_from_the_edges_start() {
        let mut f = Fixture::new(1, [0.0; 3], [100.0, 0.0, 0.0]);
        f.record(0, 1, 0x10, 0xffff, 0, 1);
        f.record(1, 0xffff, 0x20, 3, 9, 1);
        let l = f.legs(0, 0x28, 10);
        let scale = 1.0f32 * 1.2f32;
        assert_eq!((l.count, l.complete), (2, true));
        assert_eq!(l.waypoints[1].point, [scale, 0.0, 0.0]);
    }

    #[test]
    fn a_leg_far_from_the_start_ends_the_list_there() {
        let mut f = Fixture::new(1, [1000.0, 0.0, 0.0], [2000.0, 0.0, 0.0]);
        f.record(0, 1, 0x10, 0xffff, 0, 2);
        f.record(1, 0xffff, 0x20, 3, 9, 1);
        let l = f.legs(0, 0x28, 10);
        assert_eq!((l.count, l.complete), (2, false));
    }
}
