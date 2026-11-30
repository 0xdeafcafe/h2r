//! The vehicle physics type `f2360` (the jump table's `f00a0`, the hover
//! step), as a typed kernel (docs/engine/object-update-bodies-units.md,
//! "Slice 10 body"), transcribed from `h2 disasm`. Every guest
//! callee stays one [`Callout`] with the registers and stack arguments
//! retail sets; the frame is retail's, so a callee handed a pointer into it
//! (the velocity, the matrix blocks, the contact solver's vectors) sees what
//! retail wrote there. The slide `2053c0` is [`slide`], over the body's lean
//! cell.
//!
//! `f2360 (stack: object, buffer)`; `ret 8`, no answer. It reads the body
//! (`+134`, `+148`, `+25c`, `+354`, `+358`, `+370`), the definition (`+1d0`,
//! `+1f4..+22c`, `+238`, `+270`, `+27c`, `+280`) and the contact buffer
//! `205be0` filled (`+6c` the step scale), moves the three lean cells toward
//! their targets, builds the orientation blocks (`141590`, `142a60`,
//! `141f60`, `11d790`) and hands the solver `2056e0` the forces.
//!
//! The registers `xmm0..xmm7` carry values between the branches, so they are
//! [`Xmm`]'s. The frame is `0xfc` bytes of locals and four saved registers;
//! `a` below is `ESP` after the saved registers, and a retail `[esp + x]`
//! there is `a + x` (`a + x - p` with `p` bytes pushed since).

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use x87::abi::arith_op;

use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::projectile_hit::fpu::Fpu;
use crate::vehicle_leaves::slide;
use crate::sse::Sse;
use crate::xmm::Xmm;

/// Bytes of the frame below the entry's `ESP`: `0xfc` of locals and four
/// saved registers.
pub const FRAME_BYTES: u32 = 0x10c;

/// The guest functions and globals.
pub mod addr {
    pub const UNIT_SCALE: u32 = 0x000d_1210;
    pub const ROOT_VELOCITY: u32 = 0x000b_a1d0;
    pub const INVERT: u32 = 0x0014_1590;
    pub const MULTIPLY: u32 = 0x0014_2a60;
    pub const TRACE: u32 = 0x0014_1f60;
    pub const ORIENT: u32 = 0x0011_d790;
    pub const SOLVE: u32 = 0x0020_56e0;
    /// The clock record's pointer.
    pub const CLOCK: u32 = 0x0051_0c54;
    /// The first-use flag and the float it caches (the clock's rate times
    /// `[45dc68]`).
    pub const CACHE_FLAG: u32 = 0x0055_eff8;
    pub const CACHE_VALUE: u32 = 0x0055_eff4;
}
use addr::*;

fn rates<H: GuestMem + ?Sized>(h: &H, at: u32) -> [f32; 4] {
    [0, 4, 8, 12].map(|o| h.f32_at(at.wrapping_add(o)))
}

/// `value` limited to `low..=high` the way retail's compare chain does it:
/// below `low` gives `low`, otherwise above `high` gives `high`.
fn clamp_to(s: &mut Sse, value: f32, low: f32, high: f32) -> f32 {
    if s.above(low, value) {
        low
    } else if s.above(value, high) {
        high
    } else {
        value
    }
}

/// `|v|` the way retail's compare does it: `0 - v` below zero (or unordered).
fn abs_of(s: &mut Sse, v: f32) -> f32 {
    if s.below(v, 0.0) { s.sub(0.0, v) } else { v }
}

/// The pull of a lean cell that is zero: `error` (the lean error along the
/// cell's axis) gives the sign and half the reach; `rate_k` the definition's
/// rate; `hover` the hover scale where retail multiplies it in. The push is
/// minus the limit, kept inside the reach, times the step.
#[allow(clippy::too_many_arguments)]
fn pull<H: GuestMem + ?Sized>(
    s: &mut Sse,
    h: &H,
    error: f32,
    rate_k: f32,
    c27c: f32,
    hover: Option<f32>,
    cache: f32,
    step: f32,
) -> f32 {
    let zero = 0.0f32;
    let sign = if s.above(error, zero) { h.f32_at(0x0045_dbc0) } else { h.f32_at(0x0045_dbcc) };
    let magnitude = if s.below(error, zero) { s.sub(zero, error) } else { error };
    let rate = if s.below(rate_k, zero) { s.sub(zero, rate_k) } else { rate_k };
    let reach = s.mul(magnitude, cache);
    let rated = s.mul(c27c, rate);
    let mut limit = s.mul(rated, sign);
    if let Some(hover) = hover {
        limit = s.mul(limit, hover);
    }
    let toward_zero = s.sub(zero, limit);
    let low = s.sub(zero, reach);
    let held = clamp_to(s, toward_zero, low, reach);
    s.mul(held, step)
}

/// `f2360`; `entry` is the callee's `ESP` at its first instruction.
#[allow(unused_assignments, unused_variables, clippy::too_many_lines)]
pub async fn f2360<H: Callout>(h: &mut H, entry: u32, object: u32, buffer0: u32) {
    let a = entry.wrapping_sub(FRAME_BYTES);
    h.enter(a);
    let l = move |o: u32| a.wrapping_add(o);
    let mut buffer = buffer0;
    let mut f = Fpu::new();
    let (mut eax, mut ecx, mut edx, mut esi);

    let header = h.header(Datum(object));
    let body = h.read_u32(header.wrapping_add(8));
    let mut def = h.definition(h.read_u32(body));
    let mut s = Sse::new();

    // Block 1: the step, the hover scale and the lift limit.
    let step = h.f32_at(h.read_u32(CLOCK).wrapping_add(4));
    h.put_f32(l(0x10), step);
    let hover = h.f32_at(def.wrapping_add(0x280));
    h.put_f32(l(0x34), hover);
    let flags = h.read_u8(body.wrapping_add(0x348));
    let (scale, unit) = if (flags >> 4) & 1 != 0 {
        let r = h.call("hover unit scale d1210", GuestCall::new(UNIT_SCALE).eax(object)).await;
        let unit = h.f32_at(0x0045_dbc0);
        let unit_scale = f32::from_bits(r.xmm0 as u32);
        let span = s.sub(h.f32_at(def.wrapping_add(0x1d0)), unit);
        let scaled = s.mul(unit_scale, span);
        (s.add(scaled, unit), unit)
    } else {
        let unit = h.f32_at(0x0045_dbc0);
        (unit, unit)
    };
    let lift = s.mul(h.f32_at(def.wrapping_add(0x1f4)), scale);
    h.put_f32(l(0x38), lift);
    esi = body.wrapping_add(0x150);
    // The root velocity's callee may leave `xmm5..xmm7` changed; its out
    // argument is `a + 14`.
    let mut x = Xmm::new();
    x.r[5] = lift;
    x.r[6] = scale;
    x.r[7] = unit;
    let call = x.pass(GuestCall::new(ROOT_VELOCITY).eax(object).ecx(l(0x40)).args([l(0x14)]), &[5, 6, 7]);
    let r = h.call("hover root velocity ba1d0", call).await;
    x.adopt(&r, &[5, 6, 7]);
    let (lift, scale, unit) = (x.r[5], x.r[6], x.r[7]);

    // Block 2: the lean cell at `+370` slides toward the lift limit.
    let w134 = h.read_u32(body.wrapping_add(0x134));
    if (w134 >> 23) & 1 != 0 {
        h.put_f32(body.wrapping_add(0x1b8), h.f32_at(0x0045_dbcc));
    } else if h.read_u8(body.wrapping_add(0x148)) & 2 != 0 {
        h.put_f32(body.wrapping_add(0x1b8), unit);
    }
    let lift_input = h.f32_at(body.wrapping_add(0x1b8));
    let zero = 0.0f32;
    let lift_rate =
        if s.at_most(zero, lift_input) { h.f32_at(def.wrapping_add(0x1f4)) } else { h.f32_at(def.wrapping_add(0x1f8)) };
    let lean_target = s.mul(lift_rate, lift_input);
    ecx = body.wrapping_add(0x370);
    edx = def.wrapping_add(0x22c);
    let lean_at = ecx;
    let lean_now = h.f32_at(lean_at);
    let slide_step = h.f32_at(l(0x10));
    // `2053c0` over the lean at `lean_at` and the rates at `edx`: a pure
    // leaf that leaves `ecx`, `edx` and `xmm3..xmm7` alone.
    let one = h.f32_at(0x0045_dbc0);
    if s.above(lean_now, lean_target) {
        let lean = slide(lean_now, rates(h, edx), one, -1.0, slide_step);
        h.put_f32(lean_at, lean);
        if s.at_least(lean_target, lean) {
            h.put_f32(lean_at, lean_target);
        }
    } else if s.above(lean_target, lean_now) {
        let lean = slide(lean_now, rates(h, edx), one, 1.0, slide_step);
        h.put_f32(lean_at, lean);
        if s.at_least(lean, lean_target) {
            h.put_f32(lean_at, lean_target);
        }
    }
    x.r[4] = zero;
    // Block 3: the lean cells `+354`, `+358` and `+370`, each clamped to
    // plus or minus the lift limit.
    let neg_lift = s.sub(zero, lift);
    let lean_354 = s.mul(h.f32_at(body.wrapping_add(0x354)), scale);
    h.put_f32(l(0x30), lean_354);
    let clamped_354 = clamp_to(&mut s, lean_354, neg_lift, lift);
    let lean_358 = h.f32_at(body.wrapping_add(0x358));
    let inv_lift = s.div(unit, lift);
    h.put_f32(l(0x4c), inv_lift);
    let a_scaled = s.mul(clamped_354, inv_lift);
    let clamped_358 = clamp_to(&mut s, lean_358, neg_lift, lift);
    let clamped_370 = clamp_to(&mut s, h.f32_at(ecx), neg_lift, lift);
    let b_scaled = s.mul(clamped_358, inv_lift);
    x.r[0] = clamped_370;
    x.r[1] = a_scaled;
    x.r[2] = b_scaled;
    x.r[3] = inv_lift;
    // Block 4: the three lean force terms and the unit axis `n`, from the
    // velocity at `esi` and the scaled, clamped lean cells.
    let (vx, vy, vz) = (h.f32_at(esi), h.f32_at(esi.wrapping_add(4)), h.f32_at(esi.wrapping_add(8)));
    let c370_scaled = s.mul(clamped_370, inv_lift);
    f.ld(h.read_u32(esi.wrapping_add(8)));
    f.op_mem(arith_op::MUL, h.read_u32(esi));
    let c370_sq = s.mul(c370_scaled, c370_scaled);
    let mass = h.f32_at(body.wrapping_add(0x25c));
    f.chs();
    let a_sq = s.mul(a_scaled, a_scaled);
    h.write_u32(l(0x20), f.store(true));
    f.ld(h.read_u32(esi.wrapping_add(8)));
    let force_a = s.mul(mass, a_sq);
    f.op_mem(arith_op::MUL, h.read_u32(esi.wrapping_add(4)));
    let force_c = s.mul(mass, c370_sq);
    h.put_f32(l(0x1c), force_c);
    f.chs();
    h.write_u32(l(0x24), f.store(true));
    let b_sq = s.mul(b_scaled, b_scaled);
    let force_b = s.mul(mass, b_sq);
    h.put_f32(l(0x18), force_b);
    let vz_sq = s.mul(vz, vz);
    let z_axis = s.sub(unit, vz_sq);
    h.put_f32(l(0x28), z_axis);
    h.put_f32(l(0x14), force_a);
    f.ld(h.read_u32(l(0x28)));
    f.op_mem(arith_op::MUL, h.read_u32(l(0x28)));
    f.ld(h.read_u32(l(0x24)));
    f.op_mem(arith_op::MUL, h.read_u32(l(0x24)));
    f.faddp();
    f.ld(h.read_u32(l(0x20)));
    f.op_mem(arith_op::MUL, h.read_u32(l(0x20)));
    f.faddp();
    f.sqrt();
    h.write_u32(l(0x10), f.store(false));
    f.abs();
    f.ld(h.read_u32(0x0045_dbdc));
    let short = f.above();
    f.drop_top();
    let mut use_default = short;
    let (mut nx, mut ny, mut nz) = (unit, zero, zero);
    if !short {
        let len = h.f32_at(l(0x10));
        let exact_zero = !s.differs(len, zero);
        let inv_len = s.div(unit, len);
        nx = s.mul(inv_len, h.f32_at(l(0x20)));
        ny = s.mul(inv_len, h.f32_at(l(0x24)));
        nz = s.mul(inv_len, z_axis);
        h.put_f32(l(0x20), nx);
        h.put_f32(l(0x24), ny);
        h.put_f32(l(0x28), nz);
        use_default = exact_zero;
    }
    if use_default {
        nx = unit;
        ny = zero;
        nz = zero;
        h.put_f32(l(0x20), nx);
        h.put_f32(l(0x24), ny);
        h.put_f32(l(0x28), nz);
    }
    x.r[2] = nx;
    x.r[1] = ny;
    x.r[6] = nz;
    // Block 5: the lean's correction forces. `w` is the velocity crossed with
    // the unit axis `n`; `a` is the root velocity the callee wrote at
    // `l(0x40)`. Each lean error (the lean cell minus `a` projected on an
    // axis) is scaled by its force term, the hover scale and the step into a
    // push, and the three pushes along `v`, `n` and `w` make the vector at
    // `l(0x14)`.
    let wx = {
        let vz_ny = s.mul(vz, ny);
        let vy_nz = s.mul(vy, nz);
        s.sub(vz_ny, vy_nz)
    };
    let nz_vx = s.mul(nz, vx);
    h.put_f32(l(0x64), nz_vx);
    let vz_nx = s.mul(vz, nx);
    let wy = s.sub(nz_vx, vz_nx);
    h.put_f32(l(0x58), wy);
    let ny_vx = s.mul(ny, vx);
    let vy_nx = s.mul(vy, nx);
    let wz = s.sub(vy_nx, ny_vx);
    buffer = buffer0;
    h.put_f32(l(0x50), ny_vx);
    h.put_f32(l(0x5c), wz);
    let (ax, ay, az) = (h.f32_at(l(0x40)), h.f32_at(l(0x44)), h.f32_at(l(0x48)));
    let dot_v = {
        let ax_vx = s.mul(ax, vx);
        let ay_vy = s.mul(ay, vy);
        let sum = s.add(ay_vy, ax_vx);
        let vz_az = s.mul(vz, az);
        s.add(sum, vz_az)
    };
    let dot_n = {
        let az_nz = s.mul(az, nz);
        let ay_ny = s.mul(ay, ny);
        let sum = s.add(az_nz, ay_ny);
        let ax_nx = s.mul(ax, nx);
        s.add(sum, ax_nx)
    };
    h.put_f32(l(0x10), dot_n);
    let dot_w = {
        let az_wz = s.mul(az, wz);
        let ay_wy = s.mul(ay, wy);
        let sum = s.add(az_wz, ay_wy);
        let ax_wx = s.mul(ax, wx);
        s.add(sum, ax_wx)
    };
    h.put_f32(l(0x3c), dot_w);
    let hover_scale = h.f32_at(l(0x34));
    let step_6c = h.f32_at(buffer.wrapping_add(0x6c));
    let push_w = {
        let err = s.sub(lean_358, dot_w);
        let p = s.mul(err, h.f32_at(l(0x18)));
        let p = s.mul(p, hover_scale);
        s.mul(p, step_6c)
    };
    let push_n = {
        let err = s.sub(h.f32_at(ecx), dot_n);
        let p = s.mul(err, h.f32_at(l(0x1c)));
        let p = s.mul(p, hover_scale);
        s.mul(p, step_6c)
    };
    let push_v = {
        let err = s.sub(h.f32_at(l(0x30)), dot_v);
        let p = s.mul(err, h.f32_at(l(0x14)));
        let p = s.mul(p, hover_scale);
        s.mul(p, step_6c)
    };
    let along = |s: &mut Sse, v: f32, n: f32, w: f32| {
        let pv = s.mul(v, push_v);
        let pn = s.mul(n, push_n);
        let sum = s.add(pv, pn);
        let pw = s.mul(w, push_w);
        s.add(sum, pw)
    };
    let push_x = along(&mut s, vx, nx, wx);
    h.put_f32(l(0x14), push_x);
    let push_y = along(&mut s, vy, ny, wy);
    let push_z = along(&mut s, vz, nz, wz);
    h.put_f32(l(0x18), push_y);
    h.put_f32(l(0x1c), push_z);
    if h.read_u8(CACHE_FLAG) & 1 == 0 {
        h.write_u32(CACHE_FLAG, h.read_u32(CACHE_FLAG) | 1);
        let clock = h.read_u32(CLOCK);
        let rate = f32::from(h.read_u16(clock.wrapping_add(2)) as i16);
        let cached = s.mul(rate, h.f32_at(0x0045_dc68));
        h.put_f32(CACHE_VALUE, cached);
    }
    x.r[3] = dot_v;
    x.r[5] = wx;
    x.r[6] = push_y;
    x.r[7] = push_z;
    // Block 6: each lean cell that is exactly zero is pulled toward zero by
    // the definition's rate, along `v` (cell `+354`), `w` (`+358`) and `n`
    // (the cell at `ecx`); the pushes at `l(0x14)` follow.
    let (mut push_x, mut push_y, mut push_z) = (push_x, push_y, push_z);
    let cache_value = h.f32_at(CACHE_VALUE);
    let c27c = h.f32_at(def.wrapping_add(0x27c));
    if !s.differs(h.f32_at(body.wrapping_add(0x354)), zero) {
        let k = h.f32_at(def.wrapping_add(0x200));
        let delta = pull(&mut s, &*h, dot_v, k, c27c, Some(hover_scale), cache_value, step_6c);
        let dx = s.mul(delta, vx);
        push_x = s.add(dx, push_x);
        let dy = s.mul(delta, vy);
        push_y = s.add(dy, push_y);
        let dz = s.mul(vz, delta);
        push_z = s.add(dz, push_z);
        h.put_f32(l(0x14), push_x);
        h.put_f32(l(0x18), push_y);
        h.put_f32(l(0x1c), push_z);
    }
    if !s.differs(h.f32_at(body.wrapping_add(0x358)), zero) {
        let k = h.f32_at(def.wrapping_add(0x238));
        let delta = pull(&mut s, &*h, dot_w, k, c27c, None, cache_value, step_6c);
        let dx = s.mul(delta, wx);
        push_x = s.add(dx, push_x);
        let dy = s.mul(delta, wy);
        push_y = s.add(dy, push_y);
        let dz = s.mul(delta, wz);
        push_z = s.add(dz, push_z);
        h.put_f32(l(0x14), push_x);
        h.put_f32(l(0x18), push_y);
        h.put_f32(l(0x1c), push_z);
    }
    if !s.differs(h.f32_at(ecx), zero) {
        let k = h.f32_at(def.wrapping_add(0x238));
        let delta = pull(&mut s, &*h, dot_n, k, c27c, None, cache_value, step_6c);
        let dx = s.mul(delta, nx);
        push_x = s.add(dx, push_x);
        let dy = s.mul(delta, ny);
        push_y = s.add(dy, push_y);
        let dz = s.mul(delta, nz);
        push_z = s.add(dz, push_z);
        h.put_f32(l(0x14), push_x);
        h.put_f32(l(0x18), push_y);
        h.put_f32(l(0x1c), push_z);
    }
    x.r[5] = nx;
    // Block 7: the swing angle. The definition's hover constants go to
    // `l(0x60)`, `l(0x3c)` and `l(0x34)`; the angle is the signed ratio of
    // the velocity's turn against the lean, limited by `l(0x34)`, and left
    // at `l(0x10)`.
    let word_218 = h.read_u16(def.wrapping_add(0x218));
    let c270 = s.mul(h.f32_at(def.wrapping_add(0x270)), h.f32_at(0x0045_dbf8));
    h.put_f32(l(0x60), c270);
    let k_3c = h.f32_at(0x0045_e60c);
    let mut swing_limit = h.f32_at(0x0041_23ec);
    h.put_f32(l(0x3c), k_3c);
    h.put_f32(l(0x34), swing_limit);
    if word_218 == 4 {
        if (h.read_u32(body.wrapping_add(0x148)) >> 12) & 1 != 0 {
            let k = s.mul(h.f32_at(0x0047_ff30), k_3c);
            h.put_f32(l(0x3c), k);
        }
        swing_limit = h.f32_at(0x0045_e01c);
        h.put_f32(l(0x34), swing_limit);
    }
    // f2b12
    h.write_u32(l(0x68), h.read_u32(esi));
    h.write_u32(l(0x6c), h.read_u32(esi.wrapping_add(4)));
    h.write_u32(l(0x54), h.read_u32(l(0x40)));
    h.write_u32(l(0x58), h.read_u32(l(0x44)));
    let c70 = h.f32_at(0x0045_dc70);
    let ratio = if s.above(c70, h.f32_at(edx)) {
        zero
    } else {
        f.ld(h.read_u32(edx));
        f.abs();
        f.op_mem(arith_op::DIVR, h.read_u32(body.wrapping_add(0x358)));
        h.write_u32(l(0x10), f.store(true));
        h.f32_at(l(0x10))
    };
    let lean_part = if s.above(c70, h.f32_at(l(0x38))) {
        zero
    } else {
        s.mul(h.f32_at(l(0x4c)), h.f32_at(l(0x30)))
    };
    let abs_lean = abs_of(&mut s, lean_part);
    let abs_ratio = abs_of(&mut s, ratio);
    let excess = s.sub(abs_lean, abs_ratio);
    h.put_f32(l(0x30), if s.above(zero, excess) { zero } else { excess });
    // f2bcf
    f.ld(h.read_u32(l(0x58)));
    let turn = s.mul(ratio, swing_limit);
    f.op_mem(arith_op::MUL, h.read_u32(l(0x68)));
    let mut angle = s.mul(turn, h.f32_at(0x0044_5634));
    f.ld(h.read_u32(l(0x6c)));
    f.op_mem(arith_op::MUL, h.read_u32(l(0x54)));
    f.op_pop(arith_op::SUB, 1);
    f.ld(h.read_u32(l(0x38)));
    f.abs();
    f.xch(1);
    f.xch(1);
    f.op_pop(arith_op::DIV, 1);
    f.op_mem(arith_op::MUL, h.read_u32(l(0x30)));
    f.op_mem(arith_op::MUL, h.read_u32(l(0x34)));
    h.write_u32(l(0x10), f.store(true));
    let abs_angle = abs_of(&mut s, angle);
    let angle_limit = s.mul(swing_limit, h.f32_at(0x0044_08a4));
    if s.above(abs_angle, angle_limit) {
        let swing = h.f32_at(l(0x10));
        if s.at_most(zero, angle) {
            if !s.above(angle, swing) {
                angle = swing;
            }
        } else if s.above(angle, swing) {
            angle = swing;
        }
    } else {
        let swing = h.f32_at(l(0x10));
        let abs_swing = abs_of(&mut s, swing);
        let abs_angle = abs_of(&mut s, angle);
        if s.above(abs_swing, abs_angle) {
            angle = swing;
        }
    }
    // f2c75
    let neg_limit = s.sub(zero, swing_limit);
    h.put_f32(l(0x10), clamp_to(&mut s, angle, neg_limit, swing_limit));
    x.r[5] = nx;
    // Block 8: the unit axis `n` turned by the swing angle about `v`, the
    // body's cross products, and the two orientation blocks at `l(0x70)`
    // and `l(0xa4)` the callees take.
    f.ld(h.read_u32(l(0x10)));
    f.cos();
    let m_z = {
        let q = s.mul(vy, nx);
        s.sub(ny_vx, q)
    };
    let m_x = {
        let p = s.mul(vy, nz);
        let q = s.mul(vz, ny);
        s.sub(p, q)
    };
    let m_y = {
        let p = s.mul(vz, nx);
        s.sub(p, h.f32_at(l(0x64)))
    };
    let b = body.wrapping_add(0x70);
    h.write_u32(l(0x74), h.read_u32(b));
    h.write_u32(l(0x78), h.read_u32(b.wrapping_add(4)));
    h.write_u32(l(0x8c), h.read_u32(body.wrapping_add(0x7c)));
    h.write_u32(l(0x7c), h.read_u32(b.wrapping_add(8)));
    h.write_u32(l(0x94), h.read_u32(body.wrapping_add(0x84)));
    h.put_f32(l(0x98), zero);
    h.put_f32(l(0x9c), zero);
    h.put_f32(l(0xa0), zero);
    h.write_u32(l(0x4c), f.store(true));
    f.ld(h.read_u32(l(0x10)));
    let cos_a = h.f32_at(l(0x4c));
    f.sin();
    h.write_u32(l(0x38), f.store(true));
    let sin_a = h.f32_at(l(0x38));
    let (b70, b74, b78) = (h.f32_at(b), h.f32_at(b.wrapping_add(4)), h.f32_at(b.wrapping_add(8)));
    let (b7c, b80, b84) =
        (h.f32_at(body.wrapping_add(0x7c)), h.f32_at(body.wrapping_add(0x80)), h.f32_at(body.wrapping_add(0x84)));
    // The turned axis `n'`.
    let nx2 = {
        let c = s.mul(cos_a, nx);
        let t = s.mul(m_x, sin_a);
        s.add(c, t)
    };
    let nz2 = {
        let c = s.mul(cos_a, nz);
        let t = s.mul(m_z, sin_a);
        s.add(c, t)
    };
    let ny2 = {
        let c = s.mul(cos_a, ny);
        let t = s.mul(m_y, sin_a);
        s.add(c, t)
    };
    // The body's second axis crossed with its third.
    let r80 = {
        let p = s.mul(b78, b80);
        let q = s.mul(b84, b74);
        s.sub(p, q)
    };
    h.put_f32(l(0x80), r80);
    let r84 = {
        let p = s.mul(b84, b70);
        let q = s.mul(b78, b7c);
        s.sub(p, q)
    };
    h.put_f32(l(0x84), r84);
    let r88 = {
        let p = s.mul(b7c, b74);
        let q = s.mul(b70, b80);
        s.sub(p, q)
    };
    let one_mem = h.f32_at(0x0045_dbc0);
    h.write_u32(l(0x90), h.read_u32(body.wrapping_add(0x80)));
    h.put_f32(l(0x20), nx2);
    h.put_f32(l(0x24), ny2);
    h.put_f32(l(0x28), nz2);
    h.put_f32(l(0x70), one_mem);
    h.put_f32(l(0x88), r88);
    h.put_f32(l(0xa4), one_mem);
    h.write_u32(l(0xa8), h.read_u32(esi));
    // `v` crossed with `n'`.
    let cross_x = {
        let p = s.mul(vz, ny2);
        let q = s.mul(vy, nz2);
        s.sub(p, q)
    };
    h.put_f32(l(0xb4), cross_x);
    let cross_y = {
        let p = s.mul(nz2, vx);
        let q = s.mul(vz, nx2);
        s.sub(p, q)
    };
    let cross_z = {
        let p = s.mul(vy, nx2);
        let q = s.mul(ny2, vx);
        s.sub(p, q)
    };
    h.write_u32(l(0xac), h.read_u32(esi.wrapping_add(4)));
    h.write_u32(l(0xc0), h.read_u32(l(0x20)));
    h.write_u32(l(0xb0), h.read_u32(esi.wrapping_add(8)));
    h.write_u32(l(0xc4), h.read_u32(l(0x24)));
    h.write_u32(l(0xc8), h.read_u32(l(0x28)));
    h.put_f32(l(0xb8), cross_y);
    h.put_f32(l(0xbc), cross_z);
    h.put_f32(l(0xcc), zero);
    h.put_f32(l(0xd0), zero);
    h.put_f32(l(0xd4), zero);
    eax = l(0x70);
    ecx = eax;
    h.call("hover invert 141590", GuestCall::new(INVERT).eax(eax).ecx(ecx)).await;
    eax = l(0xd8);  // f2ecb
    let multiply_arg = eax;
    edx = l(0x70);  // f2ed3
    ecx = l(0xa4);  // f2ed7
    h.call("hover multiply 142a60", GuestCall::new(MULTIPLY).ecx(ecx).edx(edx).args([multiply_arg])).await;
    buffer = l(0x20);  // f2ee3
    ecx = l(0xdc);  // f2ee7
    h.call("hover trace 141f60", GuestCall::new(TRACE).ebx(buffer).ecx(ecx)).await;
    esi = l(0x40);  // f2ef3
    def = l(0x50);  // f2ef7
    eax = buffer;  // f2efb
    h.call("hover orient 11d790", GuestCall::new(ORIENT).eax(eax).esi(esi).edi(def)).await;
    x.r[2] = h.f32_at(l(0x3c));  // f2f02
    x.r[0] = h.f32_at(l(0x50));  // f2f08
    x.r[1] = 0.0;  // f2f0e
    x.mul(0, x.r[2]);  // f2f11
    x.mul(0, h.f32_at(0x0045e608));  // f2f15
    x.sub(1, x.r[2]);  // f2f1d
    if x.cmp(x.r[1], x.r[0]).ja() {
        x.r[0] = x.r[1];
    } else if x.cmp(x.r[0], x.r[2]).ja() {
        x.r[0] = x.r[2];
    }
    x.r[1] = h.f32_at(l(0x40));  // f2f33
    x.r[2] = h.f32_at(l(0x44));  // f2f39
    x.r[3] = h.f32_at(l(0x48));  // f2f3f
    eax = buffer0;  // f2f45
    x.mul(1, x.r[0]);  // f2f4c
    x.sub(1, h.f32_at(body.wrapping_add(0x94)));  // f2f50
    x.mul(2, x.r[0]);  // f2f58
    x.sub(2, h.f32_at(body.wrapping_add(0x98)));  // f2f5c
    x.mul(3, x.r[0]);  // f2f64
    x.r[0] = h.f32_at(l(0x60));  // f2f68
    x.mul(0, h.f32_at(eax.wrapping_add(0x6c)));  // f2f6e
    x.sub(3, h.f32_at(body.wrapping_add(0x9c)));  // f2f73
    x.mul(1, x.r[0]);  // f2f7b
    x.mul(2, x.r[0]);  // f2f7f
    x.mul(3, x.r[0]);  // f2f83
    x.r[0] = h.f32_at(body.wrapping_add(0x25c));  // f2f87
    x.r[4] = x.r[0];  // f2f8f
    x.mul(4, h.f32_at(l(0x14)));  // f2f92
    h.put_f32(l(0x14), x.r[4]);  // f2f98
    ecx = l(0x40);  // f2f9e
    let solve_5 = ecx;
    x.r[4] = x.r[0];  // f2fa3
    x.mul(0, h.f32_at(l(0x1c)));  // f2fa6
    x.mul(4, h.f32_at(l(0x18)));  // f2fac
    edx = l(0x14);  // f2fb2
    let solve_4 = edx;
    h.put_f32(l(0x1c), x.r[0]);  // f2fb7
    x.r[0] = h.f32_at(body.wrapping_add(0x25c));  // f2fbd
    h.put_f32(l(0x18), x.r[4]);  // f2fc7
    x.r[4] = x.r[0];  // f2fcd
    x.mul(4, x.r[1]);  // f2fd0
    let solve_2 = eax;
    eax = object;  // f2fd5
    x.r[1] = x.r[0];  // f2fdc
    x.mul(1, x.r[2]);  // f2fdf
    x.mul(0, x.r[3]);  // f2fe3
    let solve_1 = eax;
    h.put_f32(l(0x40), x.r[4]);  // f2fe8
    h.put_f32(l(0x44), x.r[1]);  // f2fee
    h.put_f32(l(0x48), x.r[0]);  // f2ff4
    h.call("hover solve 2056e0", GuestCall::new(SOLVE).args([solve_1, solve_2, 0, solve_4, solve_5])).await;
}
