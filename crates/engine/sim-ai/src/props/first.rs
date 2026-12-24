//! Props, first (lane 19): `25e430` to `25f7b0`.
//!
//! The eleven functions are table roots: the roots of the table at `0x44ad94`, called with four stack words
//! (`ret 0x10`): an unread first word (an actor for `25eea0` and `25f290`), the context `C` of the
//! selection in progress (`266640`'s), a count `n` (a word, signed: none above zero is nothing to do) and
//! `A`, the array of that many `0x78`-byte candidates the context scores. Both are the caller's stack
//! blocks, so they are read and written through guest addresses as retail does. A candidate holds, at the
//! offsets used here (`e` its address):
//!
//! | offset | what |
//! |---|---|
//! | `+0x00` | the record of its point (`P`): the position, the sector word at `+0xc`, flag bytes at `+0xe` |
//! | `+0x04` | the handle of its prop reference (low word, then the salt word) |
//! | `+0x0c` | the position the scoring works from |
//! | `+0x18`, `+0x28`, `+0x2c`, `+0x30` | distances to the actor's side |
//! | `+0x4c` | live: a clear byte takes the candidate out of the scoring |
//! | `+0x4d` | set when the candidate has been rejected |
//! | `+0x54` | its score |
//!
//! `ctx` offsets are named where they are read.

use sim_world::Handle;

use crate::actor_helpers::f1e3b00_local;
use crate::actors::character_weapon_properties_get;
use crate::cx::AiCx;
use crate::entry::{Entry, Port};
use crate::foreign;
use crate::fp;
use crate::l2::{self, NONE};
use crate::{actor_tail, orders, top, x};

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x25e430, "props::first::pre_evaluator_cornering"),
    (0x25e780, "props::first::pre_evaluator_uncover"),
    (0x25e800, "props::first::pre_evaluator_pursuit"),
    (0x25eb00, "props::first::pre_evaluator_hint_plane"),
    (0x25eb70, "props::first::pre_evaluator_panic"),
    (0x25ec90, "props::first::pre_evaluator_guard"),
    (0x25ed60, "props::first::pre_evaluator_postsearch"),
    (0x25edd0, "props::first::pre_evaluator_hide"),
    (0x25eea0, "props::first::pre_evaluator_attack"),
    (0x25f290, "props::first::pre_evaluator_combatmove"),
    (0x25f7b0, "props::first::firing_position_compute_line_of_sight"),
];

/// Functions of this module called from outside the AI: none, the table's dispatch is `266640`'s.
pub const ENTRIES: &[Entry] = &[];

/// The bytes of one candidate.
const STRIDE: u32 = 0x78;

/// `[0x4e0348]`: the structure bsp.
const BSP: u32 = 0x004e_0348;
/// `[0x4e0350]`: the scenario.
const SCENARIO: u32 = 0x004e_0350;
/// `[0x4e3b44]`: the tag index, 16 bytes a tag with its definition at `+8`.
const TAG_INDEX: u32 = 0x004e_3b44;

const ONE: f32 = 1.0;
const TWO: f32 = 2.0;
const FOUR: f32 = 4.0;
const TEN: f32 = 10.0;
const TWENTY: f32 = 20.0;
const HALF: f32 = 0.5;
const QUARTER: f32 = 0.25;
/// `[0x45dbd8]`.
const ZERO: f32 = 0.0;
/// `[0x44aed4]`: the largest finite float.
const FLOAT_MAX: f32 = f32::MAX;

fn r8(cx: &mut AiCx, at: u32) -> u8 {
    let mut b = [0u8; 1];
    cx.mem_read(at, &mut b);
    b[0]
}

fn r16(cx: &mut AiCx, at: u32) -> u16 {
    let mut b = [0u8; 2];
    cx.mem_read(at, &mut b);
    u16::from_le_bytes(b)
}

fn r32(cx: &mut AiCx, at: u32) -> u32 {
    cx.mem_u32(at)
}

fn rf(cx: &mut AiCx, at: u32) -> f32 {
    f32::from_bits(cx.mem_u32(at))
}

fn rv(cx: &mut AiCx, at: u32) -> [f32; 3] {
    [rf(cx, at), rf(cx, at.wrapping_add(4)), rf(cx, at.wrapping_add(8))]
}

fn w8(cx: &mut AiCx, at: u32, v: u8) {
    cx.mem_write(at, &[v]);
}

fn w16(cx: &mut AiCx, at: u32, v: u16) {
    cx.mem_write(at, &v.to_le_bytes());
}

fn wf(cx: &mut AiCx, at: u32, v: f32) {
    cx.set_mem_u32(at, v.to_bits());
}

fn wv(cx: &mut AiCx, at: u32, v: [f32; 3]) {
    for (i, f) in v.into_iter().enumerate() {
        wf(cx, at.wrapping_add(4 * i as u32), f);
    }
}

/// Marks a candidate rejected (`+0x4d`) and, in a context without `+0x14`, takes it out of the scoring (`+0x4c`):
/// whether it was taken out.
fn reject(cx: &mut AiCx, ctx: u32, e: u32) -> bool {
    w8(cx, e + 0x4d, 1);
    if r8(cx, ctx + 0x14) == 0 {
        w8(cx, e + 0x4c, 0);
        return true;
    }
    false
}

/// The candidates of a call: the addresses of the `n` of them when `n` (a word, signed) is above zero.
fn each(array: u32, n: i16) -> impl Iterator<Item = u32> {
    let count = if n > 0 { n as u32 } else { 0 };
    (0..count).map(move |i| array.wrapping_add(i.wrapping_mul(STRIDE)))
}

/// `[[0x4e3b44] + (tag & 0xffff) * 16 + 8]`: the definition of a tag.
fn definition(cx: &mut AiCx, tag: u32) -> u32 {
    let index = r32(cx, TAG_INDEX);
    r32(cx, index.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
}

/// `25e430` (stack 0 unread, stack 1 the context, stack 2 the count, stack 3 the candidates): places each live
/// candidate's point (`P`, flag `0x10` of its byte `+0xe` set) in the actor's frame. A candidate with bit 7 of
/// its byte `+7` is the context's own (`+0x64`, `0x70` bytes each, picked by its word `+4`): its direction is
/// kept when its dot with the candidate's vector `+0x40` is above `sqrt(0.5)`, else its word `+0x5c` is cleared; the others are
/// traced from `P` against the pathfinding element (`26c590`, then `29d7b0`) along the opposite of that vector.
/// Both ways end by adding 4 to the score `+0x54`, taking the answer byte in the word `+0x5c`, and copying the two
/// vectors to `+0x60` and `+0x6c`. A candidate of the first kind, in a context that has a plane (`+0x618`) and a
/// kind of 0 or 3, with an answer byte of 1 or 2, then has its position `+0xc` set: the answer's point moved
/// 0.15 back along the second vector and 0.25 along its side (`2104b0`).
pub async fn pre_evaluator_cornering(cx: &mut AiCx<'_>, _unread: u32, ctx: u32, n: i16, candidates: u32) {
    if r8(cx, ctx.wrapping_add(0x55)) == 0 {
        return;
    }
    let minus_one = f32::from_bits(0xbf80_0000);
    for e in each(candidates, n) {
        if r8(cx, e + 0x4c) == 0 {
            continue;
        }
        let p = r32(cx, e);
        if r8(cx, p.wrapping_add(0xe)) & 0x10 == 0 {
            continue;
        }
        let flags7 = r8(cx, e + 7);
        let (answer, b, v);
        if flags7 & 0x80 == 0 {
            let bsp = r32(cx, BSP);
            if (r32(cx, bsp.wrapping_add(0xc4)) as i32) <= 0 {
                continue;
            }
            let world = r32(cx, bsp.wrapping_add(0xc8));
            if world == 0 {
                continue;
            }
            let dir = [rf(cx, e + 0x40) * minus_one, rf(cx, e + 0x44) * minus_one, rf(cx, e + 0x48) * minus_one];
            let aux = r32(cx, p.wrapping_add(0x14));
            let (stopped, record) = x::path::f26c590_dir(cx, aux, world, p, dir, f32::from_bits(0x3eb3_3333)).await;
            if !stopped || record[0] as u8 == 0 {
                continue;
            }
            let index = record[5];
            if index == 0xffff {
                continue;
            }
            let table = r32(cx, world.wrapping_add(0xc));
            if r8(cx, table.wrapping_add(index << 4).wrapping_add(5)) & 8 == 0 {
                continue;
            }
            let cut = x::path::runtime_cornering_get_info(cx, index, world, p, dir).await;
            if !cut.ok || cut.flag == 0 {
                continue;
            }
            (answer, b, v) = (cut.flag, cut.b, cut.c);
        } else {
            let table = r32(cx, ctx.wrapping_add(0x64));
            if table == 0 {
                continue;
            }
            let at = table.wrapping_add((i32::from(r16(cx, e + 4) as i16)).wrapping_mul(0x70) as u32);
            let w = rv(cx, at.wrapping_add(0x54));
            let dot = (rf(cx, e + 0x48) * w[2] + rf(cx, e + 0x40) * w[0]) + w[1] * rf(cx, e + 0x44);
            if !(dot > f32::from_bits(0x3f35_04f3)) {
                w16(cx, e + 0x5c, 0);
                continue;
            }
            let sector = r16(cx, p.wrapping_add(0xc)) as i16;
            let from = rv(cx, at.wrapping_add(0x60));
            let (ok, moved) = x::path::f210690_checked(cx, sector, from).await;
            if !ok {
                continue;
            }
            let sector = r16(cx, p.wrapping_add(0xc)) as i16;
            let (ok, turned) = x::path::ai_reference_frame_inverse_transform_vector(cx, sector, w).await;
            if !ok {
                continue;
            }
            answer = r8(cx, e + 0x5c);
            (b, v) = (moved, turned);
        }
        if answer == 0 {
            continue;
        }
        let score = rf(cx, e + 0x54) + FOUR;
        w16(cx, e + 0x5c, i16::from(answer as i8) as u16);
        wv(cx, e + 0x60, b);
        wv(cx, e + 0x6c, v);
        wf(cx, e + 0x54, score);
        if flags7 & 0x80 != 0 {
            continue;
        }
        if r8(cx, ctx.wrapping_add(0x618)) == 0 {
            continue;
        }
        let kind = r16(cx, ctx);
        if kind != 0 && kind != 3 {
            continue;
        }
        let answer = answer as i8;
        if answer != 1 && answer != 2 {
            continue;
        }
        let step = f32::from_bits(0x3e19_999a);
        let side = ZERO - v[1];
        let q = [b[0] - v[0] * step, b[1] - v[1] * step, b[2] - v[2] * step];
        let moved = if answer == 1 {
            [q[0] - side * QUARTER, q[1] - v[0] * QUARTER, q[2]]
        } else {
            [side * QUARTER + q[0], v[0] * QUARTER + q[1], q[2]]
        };
        let sector = r16(cx, p.wrapping_add(0xc)) as i16;
        let at_sector = x::path::ai_reference_frame_transform_point(cx, sector, moved).await.unwrap_or(moved);
        wv(cx, e + 0xc, at_sector);
    }
}

/// `25e780` (stack 1 the context, stack 2 the count, stack 3 the candidates): for each live candidate (`+0x4c`) that the
/// context's integer `+0x684` does not exceed in either of its first two distances (`+0x28`, `+0x2c`), adds to its score
/// `+0x54`: 20 when the context's `+0x688` is not above zero or is above the first distance, else what `+0x688 + 20` has
/// over that distance when that is above zero, else 0.
pub fn pre_evaluator_uncover(cx: &mut AiCx, _unread: u32, ctx: u32, n: i16, candidates: u32) {
    let twenty = TWENTY;
    for e in each(candidates, n) {
        let p = e + 0x28;
        if r8(cx, p + 0x24) == 0 {
            continue;
        }
        let low = r32(cx, ctx + 0x684) as i32 as f32;
        if low > rf(cx, p) || low > rf(cx, p + 4) {
            continue;
        }
        let high = r32(cx, ctx + 0x688) as i32 as f32;
        let add = if ZERO >= high || high > rf(cx, p) {
            twenty
        } else {
            let t = (high + twenty) - rf(cx, p);
            if t > ZERO { t } else { ZERO }
        };
        let v = rf(cx, p + 0x2c) + add;
        wf(cx, p + 0x2c, v);
    }
}

/// `25e800` (stack 1 the context, stack 2 the count, stack 3 the candidates): the context's side tests. A context with a
/// vector (`+0x66c`, a plane `+0x668`) of a length above zero carries its two flags (`+0x54`, `+0x55`), and one
/// with `+4` set a prop reference (`+8`). For each live candidate: one whose handle (`+4`) has bit 15 of its high word set,
/// or whose reference does not hold the candidate's handle in its prop's list (`262b40`, `1b6070`, remembered from
/// one candidate to the next), is rejected (`+0x4d` set) and, without the context's `+0x14`, dropped; then the score `+0x54`
/// gains by the distance `+0x18` against the context's `+0x18`, by `+0x28` and the context's `+0x11`, and by the
/// two flags' dots of the candidate's vectors (`+0x34` and `+0x40`) with the context's vector.
pub async fn pre_evaluator_pursuit(cx: &mut AiCx<'_>, _unread: u32, ctx: u32, n: i16, candidates: u32) {
    let mut reference = NONE;
    let (mut memo, mut key_low, mut key_high) = (false, 0xffffu16, 0xffffu16);
    let (mut flag_a, mut flag_b) = (0u8, 0u8);
    if r8(cx, ctx + 0x668) != 0 {
        let (x, y, z) = (rf(cx, ctx + 0x66c), rf(cx, ctx + 0x670), rf(cx, ctx + 0x674));
        let mut length2 = x * x;
        length2 += y * y;
        length2 += z * z;
        if length2 > ZERO {
            flag_b = r8(cx, ctx + 0x55);
            flag_a = r8(cx, ctx + 0x54);
        }
    }
    if r8(cx, ctx + 4) != 0 {
        reference = r32(cx, ctx + 8);
    }
    let root = f32::from_bits(0x3fb5_04f3);
    for e in each(candidates, n) {
        if reference != NONE {
            let low = r16(cx, e + 6);
            let rejected = if low & 0x8000 != 0 {
                true
            } else {
                let handle = r32(cx, e + 4);
                let record = x::ai::firing_position_ref_get_definition(cx, handle).await;
                let high = if record != 0 { r16(cx, record + 0x10) } else { 0xffff };
                if !(low == key_low && high == key_high) {
                    let prop = l2::prop_ref(cx.ai, reference).prop();
                    memo = x::ai::pursuit_area_discarded(cx, prop, low, high).await;
                    (key_low, key_high) = (low, high);
                }
                memo
            };
            if rejected && reject(cx, ctx, e) {
                continue;
            }
        }
        if r8(cx, e + 0x4c) == 0 {
            continue;
        }
        let base = if r8(cx, ctx + 0x11) != 0 { ONE } else { 5.0 };
        let (c18, e18) = (rf(cx, ctx + 0x18), rf(cx, e + 0x18));
        let add = if c18 * HALF > e18 {
            base
        } else if c18 > e18 {
            let mut r = ONE / (c18 * HALF);
            r *= c18 - e18;
            r *= base;
            r
        } else {
            ZERO
        };
        let score = rf(cx, e + 0x54) + add;
        wf(cx, e + 0x54, score);
        if r8(cx, ctx + 0x618) == 0 {
            continue;
        }
        let e28 = rf(cx, e + 0x28);
        if TWENTY > e28 {
            let mut more = TWENTY - e28;
            more *= QUARTER;
            more += score;
            wf(cx, e + 0x54, more);
        } else if r8(cx, ctx + 0x11) == 0 && reject(cx, ctx, e) {
            continue;
        }
        let (px, py, pz) = (rf(cx, ctx + 0x66c), rf(cx, ctx + 0x670), rf(cx, ctx + 0x674));
        if flag_a != 0 {
            let dot = (rf(cx, e + 0x3c) * pz + rf(cx, e + 0x34) * px) + py * rf(cx, e + 0x38);
            let add = if ZERO > dot {
                if reject(cx, ctx, e) {
                    continue;
                }
                ZERO
            } else {
                let mut t = dot * root;
                if ZERO > t {
                    t = ZERO;
                }
                t * 15.0
            };
            let v = rf(cx, e + 0x54) + add;
            wf(cx, e + 0x54, v);
        }
        if flag_b != 0 {
            let dot = (rf(cx, e + 0x48) * pz + rf(cx, e + 0x44) * py) + rf(cx, e + 0x40) * px;
            if ZERO > dot {
                reject(cx, ctx, e);
                continue;
            }
            let mut t = dot * root;
            if ZERO > t {
                t = ZERO;
            }
            t *= 15.0;
            let v = t + rf(cx, e + 0x54);
            wf(cx, e + 0x54, v);
        }
    }
}

/// `25eb00` (stack 1 the context, stack 2 the count, stack 3 the candidates): in a context with a plane (`+0x618`),
/// `+0x54` and a vector (`+0x668`), multiplies each live candidate's score `+0x54` by the absolute dot of its vector
/// (`+0x34`, `+0x38`, `+0x3c`) with the context's (`+0x66c`, `+0x670`, `+0x674`), on the x87, stored as a float.
pub fn pre_evaluator_hint_plane(cx: &mut AiCx, _unread: u32, ctx: u32, n: i16, candidates: u32) {
    if r8(cx, ctx + 0x618) == 0 || r8(cx, ctx + 0x54) == 0 || r8(cx, ctx + 0x668) == 0 {
        return;
    }
    for e in each(candidates, n) {
        let p = e + 0x38;
        if r8(cx, p + 0x14) == 0 {
            continue;
        }
        let x = fp::x87();
        let a = x.mul(fp::ld(&x, rf(cx, p + 4)), fp::ld(&x, rf(cx, ctx + 0x674)));
        let b = x.mul(fp::ld(&x, rf(cx, ctx + 0x670)), fp::ld(&x, rf(cx, p)));
        let sum = x.add(a, b);
        let c = x.mul(fp::ld(&x, rf(cx, p - 4)), fp::ld(&x, rf(cx, ctx + 0x66c)));
        let sum = x.abs(x.add(sum, c));
        let v = x.store32(x.mul(sum, fp::ld(&x, rf(cx, p + 0x1c))));
        cx.set_mem_u32(p + 0x1c, v);
    }
}

/// `25eb70` (stack 1 the context, stack 2 the count, stack 3 the candidates): for each live candidate (`+0x4c`), adds to
/// `+0x54` a share of its distance `+0x18` against the context's reaches `+8` and `+0x18`: 0 inside `+8`, up to 8 out to
/// twice `+8`, then up to 8 more out to `+0x18`. In a context with a plane (`+0x618`) it then adds a share of the root of
/// its squared distance `+0x30` against `+0xc` and `+0x10`: 0 inside `+0xc`, 10 beyond `+0x10`, between them by the root.
pub fn pre_evaluator_panic(cx: &mut AiCx, _unread: u32, ctx: u32, n: i16, candidates: u32) {
    let (two, eight, ten) = (TWO, 8.0f32, TEN);
    for e in each(candidates, n) {
        let p = e + 0x18;
        if r8(cx, p + 0x34) == 0 {
            continue;
        }
        let c8 = rf(cx, ctx + 8);
        let d = rf(cx, p);
        let mut add = ZERO;
        if !(c8 > d) {
            let double = c8 * two;
            if double > d {
                add = d;
                add -= c8;
                add /= c8;
                add *= eight;
            } else {
                let mut c18 = rf(cx, ctx + 0x18);
                if c18 > d {
                    add = c18;
                    add -= d;
                    add *= eight;
                    c18 -= double;
                    add /= c18;
                }
            }
        }
        let mut score = rf(cx, p + 0x3c) + add;
        wf(cx, p + 0x3c, score);
        if r8(cx, ctx + 0x618) == 0 {
            continue;
        }
        let near = rf(cx, ctx + 0xc);
        let add = if near * near > rf(cx, p + 0x18) {
            ZERO
        } else {
            let far = rf(cx, ctx + 0x10);
            if far * far > rf(cx, p + 0x18) {
                let x = fp::x87();
                let root = x.sqrt(fp::ld(&x, rf(cx, p + 0x18)));
                let top = x.mul(x.sub(root, fp::ld(&x, near)), fp::ld(&x, ten));
                let span = x.sub(fp::ld(&x, far), fp::ld(&x, near));
                f32::from_bits(x.store32(x.div(top, span)))
            } else {
                ten
            }
        };
        score += add;
        wf(cx, p + 0x3c, score);
    }
}

/// `25ec90` (stack 1 the context, stack 2 the count, stack 3 the candidates): in a context whose `+0x18` is above zero,
/// adds to each live candidate's `+0x54` eight times what its distance `+0x18` leaves of that reach (floored at 0). A
/// context with `+0x68c` then rejects (`+0x4d` set, and `+0x4c` cleared unless the context's `+0x14`) each live
/// candidate whose handle word `+6` has its top bit set, or differs from `+0x68e`, or whose point's word `+0x10` differs
/// from `+0x690`.
pub fn pre_evaluator_guard(cx: &mut AiCx, _unread: u32, ctx: u32, n: i16, candidates: u32) {
    if rf(cx, ctx + 0x18) > ZERO && n > 0 {
        for e in each(candidates, n) {
            if r8(cx, e + 0x4c) == 0 {
                continue;
            }
            let share = rf(cx, e + 0x18) / rf(cx, ctx + 0x18);
            let mut add = (ONE - share) * 8.0;
            if ZERO > add {
                add = ZERO;
            }
            let v = add + rf(cx, e + 0x54);
            wf(cx, e + 0x54, v);
        }
    }
    if r8(cx, ctx + 0x68c) == 0 || n <= 0 {
        return;
    }
    for e in each(candidates, n) {
        if r8(cx, e + 0x4c) == 0 {
            continue;
        }
        let word = r16(cx, e + 6);
        let mut same = word & 0x8000 == 0 && word == r16(cx, ctx + 0x68e);
        if same {
            let p = r32(cx, e);
            same = r16(cx, p.wrapping_add(0x10)) == r16(cx, ctx + 0x690);
        }
        if !same {
            w8(cx, e + 0x4d, 1);
            if r8(cx, ctx + 0x14) == 0 {
                w8(cx, e + 0x4c, 0);
            }
        }
    }
}

/// `25ed60` (stack 1 the context unread, stack 2 the count, stack 3 the candidates): adds to each live candidate's `+0x54`
/// eight times what is left of 1 less a twentieth of its distance `+0x28` (floored at 0).
pub fn pre_evaluator_postsearch(cx: &mut AiCx, _unread: u32, _ctx: u32, n: i16, candidates: u32) {
    let twentieth = f32::from_bits(0x3d4c_cccd);
    for e in each(candidates, n) {
        if r8(cx, e + 0x4c) == 0 {
            continue;
        }
        let mut add = (ONE - rf(cx, e + 0x28) * twentieth) * 8.0;
        if ZERO > add {
            add = ZERO;
        }
        let v = add + rf(cx, e + 0x54);
        wf(cx, e + 0x54, v);
    }
}

/// `25edd0` (stack 1 the context, stack 2 the count, stack 3 the candidates): in a context with a plane (`+0x618`) and a
/// reach above zero (`+0x61c`), for each live candidate whose distance `+0x2c` is below the largest float: the part of
/// that distance over four fifths of the reach; below a half it rejects the candidate (`+0x4d` set, `+0x4c` cleared
/// unless the context's `+0x14`), else it is clamped to 0 to 1 and eight times it is added to `+0x54`.
pub fn pre_evaluator_hide(cx: &mut AiCx, _unread: u32, ctx: u32, n: i16, candidates: u32) {
    if r8(cx, ctx + 0x618) == 0 || !(rf(cx, ctx + 0x61c) > ZERO) {
        return;
    }
    let four_fifths = f32::from_bits(0x3f4c_cccd);
    for e in each(candidates, n) {
        let p = e + 0x2c;
        if r8(cx, p + 0x20) == 0 {
            continue;
        }
        let mut share = ONE;
        if FLOAT_MAX > rf(cx, p) {
            share = rf(cx, p) / (rf(cx, ctx + 0x61c) * four_fifths);
            if HALF > share {
                w8(cx, p + 0x21, 1);
                if r8(cx, ctx + 0x14) == 0 {
                    w8(cx, p + 0x20, 0);
                }
                continue;
            }
            if ZERO > share {
                share = ZERO;
            } else if share > ONE {
                share = ONE;
            }
        }
        let v = share * 8.0 + rf(cx, p + 0x28);
        wf(cx, p + 0x28, v);
    }
}

/// `25eea0` (stack 0 an actor, stack 1 the context, stack 2 the count, stack 3 the candidates): scores each live candidate
/// by the actor's weapon. The weapon is the one it holds (`1e1f20`), or else the one of its target's seat walk with the
/// shortest range (`+0xc`; the unit's weapon `e5280`, the element `1e5280` of the seat's own actor). The weapon's
/// reach pair `(+0x18, +0x14)` is that of the style's stance 0 (`272a00`, as `265d30` takes it), `(+0x28, +0x24)` for stance 1
/// and `(+0x30, +0x2c)` for stance 2. For a context with a plane (`+0x618`): the candidate's distance `+0x30` root against
/// the range adds up to 10, a reach pair above zero with the root below the first part adds up to 10 more (the second
/// part is floored at the context's `+0x678`), and a candidate whose point has the context's sector (`+0x65c`) adds 20. Then
/// the candidate's position against the context's `+0x278` rays (`+0x27c`, kind 2, `+0x274` of them, stride `0x1c` from
/// `+0x280`): the least squared distance to a ray ahead, adding 6, or a quarter of its root when under 12.25.
pub async fn pre_evaluator_attack(cx: &mut AiCx<'_>, actor: u32, ctx: u32, n: i16, candidates: u32) {
    let handle = Handle::from_raw(actor);
    let mut best = actor_tail::actor_weapon_properties_get(cx, handle);
    if best.is_none() {
        let target = cx.actor(handle).o26c();
        if target == NONE {
            return;
        }
        let mut walk = x::unit::fd0620(cx, target).await;
        if !x::unit::fd0690(cx, &mut walk).await {
            return;
        }
        loop {
            let object = walk[4];
            if l2::body_u8(cx, object, 0xaa) == 0 {
                let weapon = x::unit::biped_get_current_weapon(cx, object).await;
                if weapon != NONE {
                    let seat_actor = l2::body_u32(cx, object, 0x12c);
                    let definition = cx.obj(weapon).field(foreign::OBJECT_DEFINITION);
                    let asked = if seat_actor == NONE { handle } else { Handle::from_raw(seat_actor) };
                    if let Some(found) = character_weapon_properties_get(cx, asked, definition) {
                        let take = match best {
                            Some(b) => b.f0c > found.f0c,
                            None => true,
                        };
                        if take {
                            best = Some(found);
                        }
                    }
                }
            }
            if !x::unit::fd0690(cx, &mut walk).await {
                break;
            }
        }
    }
    let Some(weapon) = best else { return };
    let (mut s10, mut s30) = (weapon.f18, weapon.f14);
    if let Some(style) = orders::style_of(cx, handle) {
        let stance: i16 = if (style.byte_31 as i8) > 0 { i16::from(style.byte_31 as i8) - 1 } else { style.word_24 as i16 };
        if stance == 1 {
            (s10, s30) = (weapon.f28, weapon.f24);
        } else if stance == 2 {
            (s10, s30) = (weapon.f30, weapon.f2c);
        }
    }
    let reach = weapon.f0c;
    for e in each(candidates, n) {
        let p = e + 0x54;
        if r8(cx, p - 8) == 0 {
            continue;
        }
        if r8(cx, ctx + 0x618) != 0 {
            let x = fp::x87();
            let root = x.sqrt(fp::ld(&x, rf(cx, p - 0x24)));
            let distance = f32::from_bits(x.store32(root));
            if reach > ZERO {
                let ranged = reach * f32::from_bits(0x3f4c_cccd);
                let add = if ranged > distance { TEN } else { ranged / distance * TEN };
                let v = rf(cx, p) + add;
                wf(cx, p, v);
            }
            if s10 > ZERO && s10 > distance {
                let floor = rf(cx, ctx + 0x678);
                if !(s30 > floor) {
                    s30 = floor;
                }
                let mut span = s10 - distance;
                if s30 > ZERO {
                    let other = distance - s30;
                    if span > other {
                        span = other;
                    }
                }
                let add = if span > TWO {
                    TEN
                } else if span > ZERO {
                    span * HALF * TEN
                } else {
                    ZERO
                };
                let v = rf(cx, p) + add;
                wf(cx, p, v);
            }
            let point = r32(cx, p - 0x54);
            if r16(cx, point.wrapping_add(0xc)) == r16(cx, ctx + 0x65c) {
                let v = rf(cx, p) + TWENTY;
                wf(cx, p, v);
            }
        }
        if (r16(cx, ctx + 0x278) as i16) <= 0 {
            continue;
        }
        let rays = r16(cx, ctx + 0x274) as i16;
        let mut least = FLOAT_MAX;
        if rays > 0 {
            for k in 0..u32::from(rays as u16) {
                let item = ctx + 0x290 + k * 0x1c;
                if r16(cx, item - 0x14) != 2 {
                    continue;
                }
                let (ex, ey, ez) = (rf(cx, p - 0x48), rf(cx, p - 0x44), rf(cx, p - 0x40));
                let dx = ex - rf(cx, item - 0x10);
                let dz = ez - rf(cx, item - 8);
                let dy = ey - rf(cx, item - 0xc);
                let (ax, ay, az) = (rf(cx, item - 4), rf(cx, item), rf(cx, item + 4));
                let dot = (az * dz + ax * dx) + dy * ay;
                if !(dot > ZERO) {
                    continue;
                }
                let back = ZERO - dot;
                let px = ax * back + dx;
                let py = back * ay + dy;
                let pz = az * back + dz;
                let squared = (pz * pz + py * py) + px * px;
                if least > squared {
                    least = squared;
                }
            }
        }
        let add = if f32::from_bits(0x4144_0000) > least {
            let x = fp::x87();
            f32::from_bits(x.store32(x.mul(x.sqrt(fp::ld(&x, least)), fp::ld(&x, QUARTER))))
        } else {
            6.0
        };
        let v = rf(cx, p) + add;
        wf(cx, p, v);
    }
}

/// `25f290` (stack 0 an actor, stack 1 the context, stack 2 the count, stack 3 the candidates): the last scoring pass for a
/// context with no `+0x5b`. In a context with a plane (`+0x618`) the factor 12 is cut to 4 by the held weapon's range
/// (`1e5240`, `+0xc`) against the context's `+0x61c`, and each live candidate within the context's `+0x18` gains that
/// factor times the share of it that is left. For an actor whose squad's scenario squad (`+0x2a`, the block at
/// `[scenario] + 0x244`, `0x7c` bytes each) is a patrol (flag `0x10`, or `0x20` with a word `+0x4e`) and whose anchor
/// object (`+0x80`) is on the other side (`1df560`), each candidate gains up to 12 by its distance from the anchor against
/// reaches the anchor gives (`1b0710`, rooted); the block then ran. Then, for a context with `+0x276` and for each
/// live candidate, the least of the context's `+0x274` rays (`267a80`) of state 0 or 1 grades it: the best code of the
/// state-1 rays picks 0, 1.5, 4 (then the state-0 best's 6.5 or 10), the code of a ray ahead with a vector (`+0x40`, in
/// a context with `+0x55`) 0, 3 or 6 more; and a candidate in an actor with no block run, whose character's
/// chain has a block at `+0x5c` with bit 2 in its first byte, gains up to 10 when the least ray is under 15.
pub async fn pre_evaluator_combatmove(cx: &mut AiCx<'_>, actor: u32, ctx: u32, n: i16, candidates: u32) {
    let handle = Handle::from_raw(actor);
    if r8(cx, ctx + 0x5b) != 0 {
        return;
    }
    let mut block_ran = false;
    let twelve = 12.0f32;
    let mut factor = twelve;
    if r8(cx, ctx + 0x618) != 0
        && let Some(weapon) = actor_tail::actor_weapon_properties_get(cx, handle)
    {
        let by = weapon.f0c * f32::from_bits(0x3fc0_0000);
        let reach = rf(cx, ctx + 0x61c);
        if reach > by {
            factor = FOUR;
        } else if reach > weapon.f0c {
            let mut t = reach - weapon.f0c;
            t *= weapon.f0c;
            t *= TWO;
            factor = (ONE - t) * twelve;
            if !(factor > FOUR) {
                factor = FOUR;
            }
        }
    }
    if n > 0 {
        for e in each(candidates, n) {
            let p = e + 0x18;
            if r8(cx, p + 0x34) == 0 {
                continue;
            }
            let c18 = rf(cx, ctx + 0x18);
            if !(c18 > rf(cx, p)) {
                continue;
            }
            let mut add = ONE - rf(cx, p) / c18;
            if ZERO > add {
                add = ZERO;
            }
            add *= factor;
            let v = add + rf(cx, p + 0x3c);
            wf(cx, p + 0x3c, v);
        }
    }
    let squad = cx.actor(handle).squad();
    'anchor: {
        if squad == NONE {
            break 'anchor;
        }
        let (scenario_squad, anchor) = {
            let s = l2::squad(cx.ai, squad);
            (s.scenario_squad(), s.o80())
        };
        if scenario_squad == -1 {
            break 'anchor;
        }
        let scenario = r32(cx, SCENARIO);
        let block = r32(cx, scenario.wrapping_add(0x244));
        let element = block.wrapping_add((i32::from(scenario_squad).wrapping_mul(0x7c)) as u32);
        if element == 0 {
            break 'anchor;
        }
        let flags = r32(cx, element.wrapping_add(0x24));
        if flags & 0x10 == 0 && (flags & 0x20 == 0 || r16(cx, element.wrapping_add(0x4e)) == 0xffff) {
            break 'anchor;
        }
        if anchor == NONE {
            break 'anchor;
        }
        let anchor_team = l2::body_u16(cx, anchor, 0x138) as i16;
        let team = cx.actor(handle).team();
        if x::game::game_team_is_enemy(cx, team, anchor_team).await {
            break 'anchor;
        }
        let (near, far) = x::ai::actor_get_desired_follow_range(cx, anchor, handle).await;
        let x = fp::x87();
        let near = f32::from_bits(x.store32(x.sqrt(fp::ld(&x, near))));
        let far = f32::from_bits(x.store32(x.sqrt(fp::ld(&x, far))));
        let at = x::obj::object_get_origin(cx, anchor).await;
        for e in each(candidates, n) {
            let p = e + 0x14;
            if r8(cx, p + 0x38) == 0 {
                continue;
            }
            let x = fp::x87();
            let dx = x.sub(fp::ld(&x, rf(cx, p - 8)), fp::ld(&x, at[0]));
            let dy = x.sub(fp::ld(&x, rf(cx, p - 4)), fp::ld(&x, at[1]));
            let dz = x.sub(fp::ld(&x, rf(cx, p)), fp::ld(&x, at[2]));
            let sum = x.add(x.add(x.mul(dz, dz), x.mul(dy, dy)), x.mul(dx, dx));
            let d = x.sqrt(sum);
            let d32 = f32::from_bits(x.store32(d));
            let add = if fp::above(&x, fp::ld(&x, near), d) || !(far > d32) {
                twelve
            } else {
                (ONE - (d32 - near) / (far - near)) * twelve
            };
            let v = add + rf(cx, p + 0x40);
            wf(cx, p + 0x40, v);
        }
        block_ran = true;
    }
    if (r16(cx, ctx + 0x276) as i16) <= 0 || n <= 0 {
        return;
    }
    let (fifteen, three) = (f32::from_bits(0x4170_0000), f32::from_bits(0x4040_0000));
    for e in each(candidates, n) {
        let p = e + 0x54;
        if r8(cx, p - 8) == 0 {
            continue;
        }
        let (mut ahead, mut state0, mut vector) = (0i32, 0i32, 0i32);
        let mut least = FLOAT_MAX;
        let rays = r16(cx, ctx + 0x274) as i16;
        if rays > 0 {
            for k in 0..i32::from(rays) {
                let item = ctx.wrapping_add((k.wrapping_mul(0x1c)) as u32);
                let state = r16(cx, item + 0x27c);
                if state == 0 || state == 1 {
                    let (code, d) = x::ai::actor_perception_aiming_vector_test_blockage(cx, e + 0xc, item + 0x280, item + 0x28c, true).await;
                    if least > d {
                        least = d;
                    }
                    if state == 0 {
                        if (state0 as i16) <= code as i16 {
                            state0 = code as i32;
                        }
                    } else if (ahead as i16) <= code as i16 {
                        ahead = code as i32;
                    }
                    if code as u16 == 0 && r8(cx, ctx + 0x55) != 0 {
                        let (code, _) = x::ai::actor_perception_aiming_vector_test_blockage(cx, e + 0xc, item + 0x280, e + 0x40, false).await;
                        if (vector as i16) <= code as i16 {
                            vector = code as i32;
                        }
                    }
                }
            }
        }
        let first = if rays > 0 {
            if ahead as i16 >= 2 {
                ZERO
            } else if ahead as i16 >= 1 {
                f32::from_bits(0x3fc0_0000)
            } else if state0 as i16 >= 2 {
                FOUR
            } else if state0 as i16 >= 1 {
                f32::from_bits(0x40d0_0000)
            } else {
                TEN
            }
        } else {
            TEN
        };
        let mut score = first + rf(cx, p);
        wf(cx, p, score);
        let second = if vector as i16 >= 2 {
            ZERO
        } else if vector as i16 >= 1 {
            three
        } else {
            6.0
        };
        score += second;
        wf(cx, p, score);
        if block_ran {
            continue;
        }
        let character = cx.actor(handle).character();
        if character == NONE {
            continue;
        }
        let mut tag = character;
        let mut hops = 0u32;
        let flagged = loop {
            let def = definition(cx, tag);
            if (r32(cx, def.wrapping_add(0x5c)) as i32) > 0 {
                let data = r32(cx, def.wrapping_add(0x60));
                break data != 0 && r8(cx, data) & 4 != 0;
            }
            tag = r32(cx, def.wrapping_add(8));
            if tag == NONE {
                break false;
            }
            hops += 1;
            assert!(hops <= 0x1_0000, "sim-ai: pre_evaluator_combatmove (0x25f290): the parent chain of {character:#010x} loops");
        };
        if flagged && fifteen > least {
            let mut add = TEN;
            if least > three {
                add = (ONE - (least - three) * f32::from_bits(0x3daa_aaab)) * TEN;
            }
            score += add;
            wf(cx, p, score);
        }
    }
}

/// `25f7b0` (stack 0 an actor, stack 1 the context, stack 2 a view; `ret 0xc`): how well the actor sees the view's point. The
/// answer is the word at the view's `+8`. In a context of kind 5 with no `+0x11`: 4 when the view's `+0x18` is
/// not under 6, or the actor's cluster pair (`+0x254` and the point's sector) has no line (`11c010`); else the line from the
/// actor's eye (`+0x22c`) to the unit's position (`1e3b00`) is tested (`1697c0`): 0 when clear, 4 for a hit within
/// a length of 1, 2 when what it leaves of the line (the length times the fraction) is under 1, else 4. In any other
/// kind the answer is `1c8df0`'s for a line from the context's `+0x638` to the unit's position for words by kind
/// (1 and 2: mode 2; 0: mode 1, or mode 3 with a direction when the context has `+0x5fc`); the direction is the context's
/// `+0x62c` less the view's `+0xc`, normalised in two dimensions, or the actor's `+0x290` when that has no length.
/// A weapon element (`1e5280`) with bit 1 set makes it mode 2; a mode 2 test of a view in state 3 (`+0x5c`) lowers the unit's
/// position by 0.1.
pub async fn firing_position_compute_line_of_sight(cx: &mut AiCx<'_>, actor: u32, ctx: u32, view: u32) {
    let handle = Handle::from_raw(actor);
    let kind = r16(cx, ctx);
    let point = r32(cx, view);
    let unit = cx.actor(handle).unit();
    if kind == 5 && r8(cx, ctx + 0x11) == 0 {
        if !(f32::from_bits(0x40c0_0000) > rf(cx, view + 0x18)) {
            w16(cx, view + 8, 4);
            return;
        }
        let eye_at = view + 0xc;
        let eye = f1e3b00_local(cx, unit, [1, eye_at, 0, 0], None).await;
        let sector = if r8(cx, point.wrapping_add(0xe)) & 8 != 0 {
            let bsp = r32(cx, BSP);
            let at = rv(cx, eye_at);
            x::path::ai_scenario_find_cluster_index(cx, bsp, at).await
        } else {
            r16(cx, point.wrapping_add(0x12)) as i16
        };
        let held_target = cx.actor(handle).o26c() != NONE;
        let row = cx.actor(handle).o254();
        let origin = cx.actor(handle).o22c();
        if row != -1 && sector != -1 && !x::coll::scenario_test_pvs(cx, sector, row).await {
            w16(cx, view + 8, 4);
            return;
        }
        let flags = if held_target { 0x1580_8c0f } else { 0x1580_8c2f };
        let d = [eye[0] - origin[0], eye[1] - origin[1], eye[2] - origin[2]];
        let Some(hit) = x::coll::f1697c0_hit(cx, flags, origin, d, NONE).await else {
            w16(cx, view + 8, 0);
            return;
        };
        let x = fp::x87();
        let dx = x.sub(fp::ld(&x, eye[0]), fp::ld(&x, origin[0]));
        let dy = x.sub(fp::ld(&x, eye[1]), fp::ld(&x, origin[1]));
        let dz = x.sub(fp::ld(&x, eye[2]), fp::ld(&x, origin[2]));
        let sum = x.add(x.add(x.mul(dz, dz), x.mul(dy, dy)), x.mul(dx, dx));
        let length = x.sqrt(sum);
        let length32 = f32::from_bits(x.store32(length));
        let code = if fp::above(&x, fp::ld(&x, ONE), length) {
            4
        } else if ONE > length32 * hit.fraction {
            2
        } else {
            4
        };
        w16(cx, view + 8, code);
        return;
    }
    let mut mode: i16 = 0;
    let mut local: Option<[f32; 3]> = None;
    let mut stance = 1u32;
    let mut guest_at = 0u32;
    if kind == 1 || kind == 2 {
        stance = 2;
    } else if r8(cx, ctx + 0x5fc) != 0 {
        let origin_at = ctx + 0x62c;
        let mut d = [
            rf(cx, origin_at) - rf(cx, view + 0xc),
            rf(cx, origin_at + 4) - rf(cx, view + 0x10),
            rf(cx, origin_at + 8) - rf(cx, view + 0x14),
        ];
        stance = 3;
        guest_at = ctx + 0x600;
        let length = x::math::f2b400(cx, &mut d);
        if length > ZERO {
            d[2] = ZERO;
            local = Some(d);
        } else {
            local = Some(cx.actor(handle).facing_a());
        }
    }
    if let Some(weapon) = actor_tail::actor_weapon_properties_get(cx, handle)
        && weapon.flags & 2 != 0
    {
        stance = 2;
    }
    let mut eye = f1e3b00_local(cx, unit, [stance, view + 0xc, 0, guest_at], local).await;
    if stance == 2 && r16(cx, view + 0x5c) == 3 {
        eye[2] -= f32::from_bits(0x3dcc_cccd);
    }
    match kind as i16 {
        1 => mode = 1,
        2 => mode = if r8(cx, point.wrapping_add(0xe)) & 0x10 != 0 { 0 } else { 1 },
        3 => mode = 1,
        _ => {}
    }
    let flag_4 = !(kind == 1 || kind == 2);
    let sector = if r8(cx, point.wrapping_add(0xe)) & 8 != 0 {
        let bsp = r32(cx, BSP);
        x::path::ai_scenario_find_cluster_index(cx, bsp, eye).await
    } else {
        r16(cx, point.wrapping_add(0x12)) as i16
    };
    let flag_3 = cx.actor(handle).o26c() != NONE;
    let from = rv(cx, ctx + 0x638);
    let pass = r32(cx, ctx + 0x648);
    let column = r16(cx, ctx + 0x660) as i16;
    let sight = top::ai_test_line_of_sight(cx, from, eye, pass, (column, sector), mode, true, flag_3, flag_4, false).await;
    w16(cx, view + 8, sight.code as u16);
}

#[cfg(test)]
#[path = "first_tests.rs"]
mod tests;
