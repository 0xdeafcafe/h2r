//! `0x10cf80` (`ITEM_IMPULSE`): the item impulse, in Rust. Called by the
//! item update (`crate::sim_item`), the damage report and `0xce6b0`.
//!
//! An item at rest (body `+0x12c` bit 5) first snaps onto the plane of the
//! surface its rest record names (`+0x132` the instance placement or none,
//! `+0x134` the surface): when the impulse's squared length reaches
//! `[0x45dbdc]` and the item's marker answers (`0xb8d30`), the marker's
//! point is moved to `0.05` in front of the plane and placed (`0xb75a0`).
//! The rest record is then cleared (`0x10c850`). The impulse is added to
//! the position, a spin to the angular velocity (along the marker's
//! forward, or about the up vector crossed with the impulse, scaled by
//! random draws), and both are written (`0xb77d0`, `0x10d5f0`).
//!
//! The plane: on a retail map the surface row's plane word, fetched as
//! `0x14a300` fetches it, from the structure BSP or the instance
//! definition's (then transformed by the placement's matrix). The lifted
//! body reads row `+0x134` with no test for none. On a wide map a rest
//! record whose surface is none takes the plane of the wide hit held for
//! the item ([`super::sites`]), when its BSP is the one the record names;
//! with none held the snap is skipped through a named gap.
//!
//! The frame is retail's (`0xb0` bytes below the entry's `ESP`), so every
//! pointer a callee takes is the one the lifted body passed: the marker
//! block at `+0x40` (its point at `+0xa0`, its forward at `+0x94`), the
//! plane at `+0x2c`, the snapped point and then the position at `+0x1c`,
//! the spin at `+0x10`, the angular velocity at `+0x2c`.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_collision::wide_level;
use sim_objects::projectile_hit::fpu::Fpu;
use x87::abi::arith_op;

use super::sector::{fetch_plane, wide_plane_words};
use super::{above, add, mul, sub, DEFINITIONS, DEFINITION_BSP, DEFINITION_BYTES, NONE, PLACEMENTS, PLACEMENT_BYTES, PLACEMENT_DEFINITION, STRUCTURE, STRUCTURE_BSP};
use crate::callouts::{self, Scratch};

/// The label of the entry.
pub const LABEL: &str = "item impulse: typed";

/// The frame below the entry's `ESP`, and its slots.
const FRAME: u32 = 0xb0;
/// The frame before `push ebx` (the call `0x10d4e0` is made from it).
const FRAME_EARLY: u32 = 0xac;
const SPIN: u32 = 0x10;
const POINT: u32 = 0x1c;
const LENGTH: u32 = 0x28;
const PLANE: u32 = 0x2c;
const ANGULAR: u32 = 0x2c;
const DRAW: u32 = 0x3c;
const MARKER: u32 = 0x40;
const MARKER_FORWARD: u32 = 0x94;
const MARKER_POINT: u32 = 0xa0;

const OBJECTS: u32 = 0x004e_0300;
const TAG_ENTRIES: u32 = 0x004e_3b44;
const GAME_GLOBALS: u32 = 0x004e_6948;
const RANDOM: u32 = 0x004e_7408;
const UP: u32 = 0x0046_87b0;

/// `[0x45dbdc]`, `1e-4`.
const EPSILON: u32 = 0x38d1_b717;
/// `[0x45dc1c]`, `0.05`: how far in front of the plane the point goes.
const STANDOFF: u32 = 0x3d4c_cccd;
/// `[0x45dc50]`: a 16-bit draw to `[0, 1]`.
const DRAW_SCALE: u32 = 0x3780_0080;
/// `[0x4123ec]`, `pi / 2`.
const HALF_PI: u32 = 0x3fc9_0fdb;
/// The marker's name and its flags (`0xb8d30`'s stack 1 and 2).
const MARKER_NAME: u32 = 0x0c00_00c1;

const FLAGGED: u32 = 0x0010_d4e0;
const MARKER_CALL: u32 = 0x000b_8d30;
const PLACE: u32 = 0x000b_75a0;
const CLEAR_REST: u32 = 0x0010_c850;
const RANDOM_RANGE: u32 = 0x0002_59d0;
const NORMALIZE: u32 = 0x0003_0bf0;
const RANDOM_AXIS: u32 = 0x0014_62e0;
const SET_VELOCITY: u32 = 0x000b_77d0;
const DAMPED: u32 = 0x0010_d5f0;

/// Every guest function the entry calls.
pub const GUEST_CALLS: &[u32] =
    &[FLAGGED, MARKER_CALL, PLACE, CLEAR_REST, RANDOM_RANGE, NORMALIZE, RANDOM_AXIS, SET_VELOCITY, DAMPED];

/// Guest memory through the entry's context; a fault stops the game with
/// the address named, as the other typed entries do.
struct G<'a>(&'a Cx);

impl G<'_> {
    fn u32(&self, at: u32) -> u32 {
        crate::sim_vehicle::fault("item impulse: read", at, self.0.read(|m| m.u32(at)))
    }
    fn u16(&self, at: u32) -> u16 {
        crate::sim_vehicle::fault("item impulse: read", at, self.0.read(|m| m.u16(at)))
    }
    fn u8(&self, at: u32) -> u8 {
        crate::sim_vehicle::fault("item impulse: read", at, self.0.read(|m| m.u8(at)))
    }
    fn f(&self, at: u32) -> f32 {
        f32::from_bits(self.u32(at))
    }
    fn put(&self, at: u32, words: &[u32]) {
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        crate::sim_vehicle::fault("item impulse: write", at, self.0.write(|m| m.write(at, &bytes)));
    }
    /// The generator's inline draw (`imul 19660Dh; add 3C6EF35Fh; shr 16`).
    fn draw(&self, state: u32) -> u32 {
        let v = self.u32(state).wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
        self.put(state, &[v]);
        v >> 16
    }
}

/// The plane the rest record names, as `0x10cf80` reads it: `None` when a
/// wide map's rest record has no plane to give.
fn rest_plane(g: &G, object: u32, body: u32, out: u32) -> Option<[f32; 4]> {
    let instance = g.u16(body + 0x132);
    let surface = g.u16(body + 0x134);
    let (bsp, matrix) = if instance == 0xffff {
        (g.u32(STRUCTURE_BSP), None)
    } else {
        let s = g.u32(STRUCTURE);
        let placement = g.u32(s + PLACEMENTS).wrapping_add((instance as i16 as i32 as u32).wrapping_mul(PLACEMENT_BYTES));
        let definition = g.u16(placement + PLACEMENT_DEFINITION) as i16 as i32 as u32;
        let bsp = g.u32(s + DEFINITIONS).wrapping_add(definition.wrapping_mul(DEFINITION_BYTES)).wrapping_add(DEFINITION_BSP);
        (bsp, Some(placement))
    };
    let words = if surface == 0xffff && wide_level::installed() {
        held_plane(object, bsp)?
    } else {
        let row = g.u32(bsp.wrapping_add(0x2c)).wrapping_add((surface as i16 as i32 as u32).wrapping_mul(8));
        let word = g.u16(row);
        crate::sim_vehicle::fault("item impulse: plane", bsp, g.0.read(|m| fetch_plane(m, bsp, word)))
    };
    // The fetch writes the plane to the frame (`+0x2c`), as `0x14a300` does.
    g.put(out, &words);
    let [a, b, c, d] = words.map(f32::from_bits);
    let Some(p) = matrix else { return Some([a, b, c, d]) };
    // The placement's matrix: forward `+4..`, left `+0x10..`, up `+0x1c..`,
    // position `+0x28..`, scale `+0`.
    let m = |o: u32| g.f(p.wrapping_add(o));
    let x = add(add(mul(m(0x1c), c), mul(m(0x10), b)), mul(m(0x04), a));
    let y = add(add(mul(m(0x20), c), mul(m(0x14), b)), mul(m(0x08), a));
    let z = add(add(mul(m(0x24), c), mul(m(0x18), b)), mul(m(0x0c), a));
    let w = add(add(mul(m(0x30), z), mul(m(0x2c), y)), mul(m(0x28), x));
    let w = add(w, mul(m(0x00), d));
    Some([x, y, z, w])
}

/// The plane of the wide hit held for `object`, whose BSP must be the one
/// at `bsp`.
fn held_plane(object: u32, bsp: u32) -> Option<[u32; 4]> {
    let held = wide_level::hits().held(object).copied();
    let named = wide_level::named(bsp).map(|(id, _)| id);
    match held {
        Some(hit) if Some(hit.bsp) == named => match wide_level::plane_of_hit(&hit) {
            Some(p) => Some(wide_plane_words(&p)),
            None => logging::gap!(None, "item impulse: the held wide hit's plane {} is not in its BSP", hit.plane.get()),
        },
        Some(_) => logging::gap!(None, "item impulse: the held wide hit is on another BSP than the rest record's; the snap is skipped"),
        None => logging::gap!(None, "item impulse: a rest record with no surface holds no wide hit; the snap is skipped"),
    }
}

/// `10cf80 (vector: eax, object: stack 0, flag: stack 1 low byte)`; `ret 8`.
pub async fn impulse_entry(cx: Cx) -> EntryResult {
    let vector = cx.entry().eax;
    let object = cx.arg(0)?;
    let flag = cx.arg(1)? as u8;
    let g = G(&cx);
    let frame = Scratch::new(&cx, FRAME);
    let s = |o: u32| frame.at(o);
    // Callers read no register back.
    let done = || Ok(Ret::new(0, 8));

    let headers = g.u32(g.u32(OBJECTS) + 0x44);
    let body = g.u32(headers.wrapping_add((object & 0xffff) * 12 + 8));
    let flags = |g: &G| g.u8(body + 0x12c);
    if flags(&g) & 0x80 != 0 || g.u32(body + 0x14) != NONE || flags(&g) & 1 != 0 {
        return done();
    }
    if flag != 0 && g.u32(g.u32(GAME_GLOBALS) + 8) != 2 {
        let definition = g.u32(g.u32(TAG_ENTRIES).wrapping_add((g.u32(body) & 0xffff) << 4).wrapping_add(8));
        if (g.u32(definition + 0xbc) >> 1) & 1 != 0 {
            callouts::call(&cx, "item impulse 10d4e0", GuestCall::new(FLAGGED).edx(object).reserve(FRAME_EARLY)).await;
        }
    }

    let v = |g: &G| [g.f(vector), g.f(vector + 4), g.f(vector + 8)];
    let mut clear = true;
    if flags(&g) & 0x20 != 0 {
        let [x, y, z] = v(&g);
        let length2 = add(add(mul(x, x), mul(y, y)), mul(z, z));
        if above(f32::from_bits(EPSILON), length2) {
            clear = false;
        } else if marker(&cx, &frame, object).await {
            if let Some([a, b, c, d]) = rest_plane(&g, object, body, s(PLANE)) {
                let [px, py, pz] = [g.f(s(MARKER_POINT)), g.f(s(MARKER_POINT + 4)), g.f(s(MARKER_POINT + 8))];
                let distance = sub(add(add(mul(pz, c), mul(py, b)), mul(a, px)), d);
                let k = sub(f32::from_bits(STANDOFF), distance);
                let snapped = [add(mul(a, k), px), add(mul(b, k), py), add(mul(c, k), pz)];
                g.put(s(POINT), &snapped.map(f32::to_bits));
                let call = GuestCall::new(PLACE).eax(s(POINT)).ecx(0).edx(0).args([object, 0, 0]);
                callouts::call(&cx, "item impulse b75a0", frame.below(call)).await;
            }
        }
    }
    if clear {
        callouts::call(&cx, "item impulse 10c850", frame.below(GuestCall::new(CLEAR_REST).ecx(object))).await;
    }

    // The spin, its last component still on the x87 stack with the scale
    // under it, as retail leaves both at the merge (`0x10d431`).
    let mut f = Fpu::new();
    let along = g.u32(body + 0x14c) == NONE && g.u8(body + 0xc1) & 1 != 0 && flags(&g) & 0x60 != 0;
    let [sx, sy] = if along {
        let forward = if marker(&cx, &frame, object).await {
            [0, 4, 8].map(|o| g.u32(s(MARKER_FORWARD + o)))
        } else {
            let up = g.u32(UP);
            [0, 4, 8].map(|o| g.u32(up + o))
        };
        g.put(s(POINT), &forward);
        let call = GuestCall::new(RANDOM_RANGE).ecx(g.u32(RANDOM)).args([HALF_PI | 0x8000_0000, HALF_PI]);
        let regs = callouts::call(&cx, "item impulse 259d0", frame.below(call)).await;
        let r = regs.st0.unwrap_or_else(|| logging::gap!([0; 10], "item impulse: 259d0 left nothing in st(0)"));
        f.ld_f80(r);
        let mut spin = [0; 2];
        for (k, x) in spin.iter_mut().enumerate() {
            f.ld(g.u32(s(POINT) + 4 * k as u32));
            f.op_st(arith_op::MUL, 0, 1);
            *x = f.store(true);
        }
        f.ld(g.u32(s(POINT + 8)));
        spin
    } else {
        let rng = g.u32(RANDOM);
        let [x, y, z] = [0, 4, 8].map(|o| g.u32(vector + o));
        f.ld(z);
        f.ld(y);
        f.ld(x);
        f.ld_st(1);
        f.op_st(arith_op::MUL, 0, 2);
        f.ld_st(3);
        f.op_st(arith_op::MUL, 0, 4);
        f.faddp();
        f.ld_st(1);
        f.op_st(arith_op::MUL, 0, 2);
        f.faddp();
        f.sqrt();
        f.store_st(3, true);
        f.drop_top();
        f.drop_top();
        g.put(s(LENGTH), &[f.store(false)]);
        f.ld(EPSILON);
        let short = f.above();
        f.drop_top();
        if short {
            let r = g.draw(rng);
            g.put(s(LENGTH), &[r]);
            f.ld_int(g.u32(s(LENGTH)) as i32);
            f.op_mem(arith_op::MUL, DRAW_SCALE);
            g.put(s(LENGTH), &[f.store(true)]);
        }
        // The up vector crossed with the impulse.
        let up = g.u32(UP);
        let u = |k: u32| g.f(up + 4 * k);
        let w = |k: u32| g.f(vector + 4 * k);
        let cx_ = sub(mul(u(1), w(2)), mul(u(2), w(1)));
        g.put(s(SPIN), &[cx_.to_bits()]);
        let cy = sub(mul(u(2), w(0)), mul(u(0), w(2)));
        g.put(s(SPIN + 4), &[cy.to_bits()]);
        let cz = sub(mul(u(0), w(1)), mul(u(1), w(0)));
        g.put(s(SPIN + 8), &[cz.to_bits()]);
        let length = callouts::call(&cx, "item impulse 30bf0", frame.below(GuestCall::new(NORMALIZE).eax(s(SPIN)))).await;
        if !above(f32::from_bits(length.xmm0 as u32), 0.0) {
            let call = GuestCall::new(RANDOM_AXIS).eax(s(SPIN)).edx(rng);
            callouts::call(&cx, "item impulse 1462e0", frame.below(call)).await;
        }
        let r = g.draw(rng);
        g.put(s(DRAW), &[r]);
        f.ld_int(g.u32(s(DRAW)) as i32);
        f.op_mem(arith_op::MUL, DRAW_SCALE);
        f.op_mem(arith_op::MUL, g.u32(s(LENGTH)));
        f.op_mem(arith_op::MUL, HALF_PI);
        let mut spin = [0; 2];
        for (k, x) in spin.iter_mut().enumerate() {
            f.ld(g.u32(s(SPIN) + 4 * k as u32));
            f.op_st(arith_op::MUL, 0, 1);
            *x = f.store(true);
        }
        f.ld(g.u32(s(SPIN + 8)));
        spin
    };
    f.op_st(arith_op::MUL, 0, 1);
    let sz = f.store(true);
    f.drop_top();
    g.put(s(SPIN), &[sx, sy, sz]);

    let [x, y, z] = v(&g);
    let position = [add(g.f(body + 0x88), x), add(g.f(body + 0x8c), y), add(g.f(body + 0x90), z)];
    g.put(s(POINT), &position.map(f32::to_bits));
    let spin = [sx, sy, sz].map(f32::from_bits);
    let angular = [add(spin[0], g.f(body + 0x94)), add(g.f(body + 0x98), spin[1]), add(g.f(body + 0x9c), spin[2])];
    g.put(s(ANGULAR), &angular.map(f32::to_bits));
    let call = GuestCall::new(SET_VELOCITY).eax(s(ANGULAR)).esi(object).args([s(POINT)]);
    callouts::call(&cx, "item impulse b77d0", frame.below(call)).await;
    callouts::call(&cx, "item impulse 10d5f0", frame.below(GuestCall::new(DAMPED).eax(object))).await;
    done()
}

/// `0xb8d30` on the item's marker: whether it answered. Its block is the
/// frame's `+0x40`.
async fn marker(cx: &Cx, frame: &Scratch, object: u32) -> bool {
    let call = GuestCall::new(MARKER_CALL).ebx(frame.at(MARKER)).ecx(0).args([object, MARKER_NAME, 1]);
    callouts::call(cx, "item impulse b8d30", frame.below(call)).await.eax as u16 != 0
}

pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::ITEM_IMPULSE, LABEL, |cx| -> EntryFuture { Box::pin(impulse_entry(cx)) })
        .replaces_guest();
}
