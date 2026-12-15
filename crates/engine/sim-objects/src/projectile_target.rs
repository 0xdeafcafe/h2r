//! The projectile's target point `f87f0` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Projectile tree"), read at its
//! address with `h2 disasm`.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `f87f0` | `ebx` out vector; stack: object | the point, in the out vector; `ret 4` |
//!
//! The target's point (`f86f0` over the body's `+144`) is led by the
//! target's own velocity (the body's `+88`) when the definition's `+198` is
//! positive, then, by the definition's flags `+bc`:
//!
//! | Bit | Meaning |
//! |---|---|
//! | 9 | the point turns about the up vector's cross with the direction to the target, by the clock's phase, scaled by the distance |
//! | 7 | the point is the target's, unmoved |
//! | none | the point wanders by two noise draws (`17c900`), scaled by how far the target is |
//!
//! The x87 sequences (lengths, the sines and cosines) run on the `x87`
//! model under the game's control word, in retail's order and stack, so
//! the intermediates keep their extra bits; the rest is SSE and is `f32`.
//! The frame is retail's: `0x30` bytes at `ESP - 0x30` and, below it, the
//! three registers it saves.

use std::future::Future;

use guest_layout::Datum;
use x87::abi::{self as fp, ARITH_POP, X87Abi, arith_op, src_kind, unary_op};

use crate::damage::guest::{GuestMem, ONE, SMALL};

/// Bytes of the frame, below the entry's `ESP`.
pub const FRAME_BYTES: u32 = 0x30;
/// The x87 control word the game runs under.
pub const CONTROL_WORD: u16 = 0x027f;

/// The image's constants, `f32` each.
mod k {
    pub const MAX_STEP: u32 = 0x0045_dc0c;
    pub const FAR: u32 = 0x0045_dc00;
    pub const FAR_CAP: u32 = 0x0044_ae88;
    pub const FAR_SCALE: u32 = 0x0045_dc68;
    pub const CLOSE_SCALE: u32 = 0x0045_dc1c;
    pub const PHASE_SCALE: u32 = 0x0045_e180;
    pub const NOISE_SCALE: u32 = 0x0045_dc64;
    pub const NOISE_A: u32 = 0x0043_f17c;
    pub const NOISE_B: u32 = 0x0041_23ec;
    pub const NOISE_BIAS: u32 = 0x0045_dddc;
}
/// The up vector's pointer.
pub const UP: u32 = 0x0046_87b0;
/// The clock record's pointer: a byte `+0` (running), the rate `+4`, the
/// count `+8`.
pub const CLOCK: u32 = 0x0051_0c54;
/// The noise channel `17c900` is asked for.
pub const NOISE_CHANNEL: u32 = 0x0a;

/// The body's fields.
pub mod body {
    pub const POSITION: u32 = 0x30;
    pub const VELOCITY: u32 = 0x88;
    pub const SEAT: u32 = 0x144;
}
/// The definition's fields.
pub mod def {
    pub const HOMING: u32 = 0x198;
    pub const FLAGS: u32 = 0xbc;
}

/// The frame's slots: retail's `[esp + x]` with `esp = ESP - 0x30 - 12`,
/// so `at(x) = f - 12 + x`.
mod slot {
    pub const LENGTH: u32 = 0x0c;
    pub const SCRATCH: u32 = 0x10;
    pub const NOISE: u32 = 0x14;
    pub const DIRECTION: u32 = 0x18;
    pub const POINT: u32 = 0x24;
    pub const VECTOR: u32 = 0x30;
    pub const PHASE: u32 = 0x40;
}

/// What `f87f0` calls.
pub trait TargetHost: GuestMem {
    /// `f86f0 (ecx: the seat, edi: out)`: the target's point.
    fn seat_point(&mut self, seat: u32, out: u32) -> impl Future<Output = ()> + Send;
    /// `ba1d0 (eax: object, ecx: out; stack: 0)`: the object's vector.
    fn object_vector(&mut self, object: u32, out: u32) -> impl Future<Output = ()> + Send;
    /// `30bf0 (eax: vector) -> xmm0`: normalises in place; the length.
    fn normalize(&mut self, vector: u32) -> impl Future<Output = f32> + Send;
    /// `17c900 (eax: channel; stack: x) -> xmm0`: a noise draw.
    fn noise(&mut self, channel: u32, x: f32) -> impl Future<Output = f32> + Send;
}

/// The x87 under the game's control word, one retail sequence at a time.
struct Fpu(X87Abi);

impl Fpu {
    fn new() -> Self {
        Fpu(X87Abi { control: CONTROL_WORD, ..X87Abi::default() })
    }

    fn ok(&self, what: &str, code: u32) -> u32 {
        if code & fp::status::MASK != fp::status::OK || self.0.status & fp::SW_ES != 0 {
            logging::gap!((), "projectile target: the x87 model refuses the {what} ({code:#x})");
        }
        code
    }

    fn ld(&mut self, bits: u32) {
        let c = fp::ld_f32(&mut self.0, bits);
        self.ok("fld", c);
    }

    fn ld_st(&mut self, i: u32) {
        let c = fp::ld_st(&mut self.0, i);
        self.ok("fld st", c);
    }

    /// `fadd`/`fsub`/`fmul st, dword`.
    fn op_mem(&mut self, op: u32, bits: u32) {
        let c = fp::arith(&mut self.0, op, 0, src_kind::F32, u64::from(bits));
        self.ok("arithmetic", c);
    }

    /// `fmul st, st(i)`.
    fn mul_st(&mut self, i: u32) {
        let c = fp::arith(&mut self.0, arith_op::MUL, 0, src_kind::ST, u64::from(i));
        self.ok("fmul st", c);
    }

    /// `faddp`.
    fn faddp(&mut self) {
        let c = fp::arith(&mut self.0, arith_op::ADD | ARITH_POP, 1, src_kind::ST, 0);
        self.ok("faddp", c);
    }

    /// `fmul st, st(1)` is `mul_st(1)`; `fmulp` is not used.
    fn unary(&mut self, op: u32) {
        let c = fp::unary(&mut self.0, op);
        self.ok("unary", c);
    }

    /// `fst dword` (`pop` false) or `fstp dword`.
    fn store(&mut self, pop: bool) -> u32 {
        let (code, st) = fp::st_f32(&self.0, 0);
        self.ok("store", code);
        fp::store_commit(&mut self.0, st.status, pop);
        st.value
    }

    /// `fcomip st, st(1)`: whether `st(0)` is above `st(1)` (`ja`).
    fn above(&mut self) -> bool {
        let flags = fp::cmp(&mut self.0, 0, src_kind::ST, 1, 1, true);
        self.ok("fcomip", flags) & (fp::EFL_CF | fp::EFL_ZF) == 0
    }

    /// `fstp st(0)`.
    fn drop_top(&mut self) {
        let c = fp::st_st(&mut self.0, 0, true);
        self.ok("fstp st", c);
    }
}

/// `fld st0; fmul st, st(1); fld st2; fmul st, st(3); faddp; fld st3; fmul
/// st, st(4); faddp; fsqrt` over three values pushed, the last on top (`c`,
/// `b`, `a` from the top): `sqrt((a * a + b * b) + c * c)`, on top.
fn root_of_squares(f: &mut Fpu) {
    f.ld_st(0);
    f.mul_st(1);
    f.ld_st(2);
    f.mul_st(3);
    f.faddp();
    f.ld_st(3);
    f.mul_st(4);
    f.faddp();
    f.unary(unary_op::SQRT);
}

/// `comiss`-clamp: below `lo` is `lo`, above `hi` is `hi`, else (a NaN
/// included) the value itself, as retail's `comiss`/`jbe` pairs choose.
fn clamp(v: f32, lo: f32, hi: f32) -> f32 {
    if lo > v {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

/// `f87f0 (ebx: out; stack: object)`; `ret 4`. `f` is the frame's base,
/// `ESP - FRAME_BYTES`.
pub async fn target_point<H: TargetHost>(h: &mut H, f: u32, object: u32, out: u32) {
    let e = f.wrapping_sub(12);
    let at = |x: u32| e.wrapping_add(x);
    h.enter(e);
    let body = h.body(Datum(object));
    let definition = h.definition(h.read_u32(body));
    h.write_u32(at(slot::SCRATCH), definition);
    let seat = body.wrapping_add(body::SEAT);
    h.seat_point(seat, at(slot::POINT)).await;

    // The direction from the body to the point, and its length.
    let mut fpu = Fpu::new();
    let bp = |h: &H, i: u32| h.read_u32(body.wrapping_add(body::POSITION + 4 * i));
    let pt = |h: &H, i: u32| h.read_u32(at(slot::POINT + 4 * i));
    fpu.ld(pt(h, 0));
    fpu.op_mem(arith_op::SUB, bp(h, 0));
    let dx = fpu.store(true);
    h.write_u32(at(slot::DIRECTION), dx);
    fpu.ld(pt(h, 1));
    fpu.op_mem(arith_op::SUB, bp(h, 1));
    let dy = fpu.store(true);
    h.write_u32(at(slot::DIRECTION + 4), dy);
    fpu.ld(pt(h, 2));
    fpu.op_mem(arith_op::SUB, bp(h, 2));
    let dz = fpu.store(false);
    h.write_u32(at(slot::DIRECTION + 8), dz);
    fpu.op_mem(arith_op::MUL, dz);
    fpu.ld(dy);
    fpu.op_mem(arith_op::MUL, dy);
    fpu.faddp();
    fpu.ld(dx);
    fpu.op_mem(arith_op::MUL, dx);
    fpu.faddp();
    fpu.unary(unary_op::SQRT);
    let length = fpu.store(false);
    h.write_u32(at(slot::LENGTH), length);
    fpu.unary(unary_op::ABS);
    fpu.ld(h.read_u32(SMALL));
    let too_short = fpu.above();
    fpu.drop_top();

    let mut dir = [f32::from_bits(dx), f32::from_bits(dy), f32::from_bits(dz)];
    if too_short {
        h.put_f32(at(slot::LENGTH), 0.0);
    } else {
        let inv = h.f32_at(ONE) / f32::from_bits(length);
        dir = [inv * dir[0], dir[1] * inv, dir[2] * inv];
        for (i, c) in dir.into_iter().enumerate() {
            h.put_f32(at(slot::DIRECTION + 4 * i as u32), c);
        }
    }

    // Leading a moving target.
    let homing = h.f32_at(definition.wrapping_add(def::HOMING));
    if homing > 0.0 {
        let vel = |h: &H, i: u32| h.read_u32(body.wrapping_add(body::VELOCITY + 4 * i));
        let mut fpu = Fpu::new();
        fpu.ld(vel(h, 2));
        fpu.ld(vel(h, 1));
        fpu.ld(vel(h, 0));
        root_of_squares(&mut fpu);
        let speed = fpu.store(true);
        h.write_u32(at(slot::SCRATCH), speed);
        // `fld [eps]; fld speed; fcomip st, st(1)`, `jbe` skips.
        let mut fpu = Fpu::new();
        fpu.ld(h.read_u32(SMALL));
        fpu.ld(speed);
        if fpu.above() {
            let who = h.read_u32(seat);
            h.object_vector(who, at(slot::VECTOR)).await;
            let reach = h.normalize(at(slot::VECTOR)).await;
            let max = h.f32_at(k::MAX_STEP);
            let ratio = h.f32_at(at(slot::LENGTH)) / f32::from_bits(speed);
            let ratio = clamp(ratio, 0.0, max);
            let step = clamp(homing * reach * ratio, 0.0, max);
            for i in 0..3 {
                let w = h.f32_at(at(slot::VECTOR + 4 * i));
                let led = w * step + h.f32_at(at(slot::POINT + 4 * i));
                h.put_f32(at(slot::POINT + 4 * i), led);
            }
            let d = |h: &H, i: u32| h.f32_at(at(slot::DIRECTION + 4 * i));
            dir = [d(h, 0), d(h, 1), d(h, 2)];
        }
    }

    let flags = h.read_u32(definition.wrapping_add(def::FLAGS));
    let length = h.f32_at(at(slot::LENGTH));
    if (flags >> 9) & 1 != 0 && length > h.f32_at(SMALL) {
        turn(h, at, out, dir).await;
        return;
    }
    if (flags >> 7) & 1 != 0 {
        for i in 0..3 {
            let v = h.read_u32(at(slot::POINT + 4 * i));
            h.write_u32(out.wrapping_add(4 * i), v);
        }
        return;
    }
    wander(h, at, out, body, object).await;
}

/// The turn about the up vector's cross (`f89ed`..`f8bff`).
async fn turn<H: TargetHost>(h: &mut H, at: impl Fn(u32) -> u32, out: u32, dir: [f32; 3]) {
    let [dx, dy, dz] = dir;
    let up = h.read_u32(UP);
    let u = [h.f32_at(up), h.f32_at(up.wrapping_add(4)), h.f32_at(up.wrapping_add(8))];
    let c = [dz * u[1] - u[2] * dy, u[2] * dx - dz * u[0], u[0] * dy - dx * u[1]];
    for (i, v) in c.into_iter().enumerate() {
        h.put_f32(at(slot::VECTOR + 4 * i as u32), v);
    }
    h.normalize(at(slot::VECTOR)).await;

    // The phase: the clock's count at its rate, while it runs.
    let clock = h.read_u32(CLOCK);
    let phase0 = if clock != 0 && h.read_u8(clock) != 0 {
        (h.read_u32(clock.wrapping_add(8)) as i32 as f32) * h.f32_at(clock.wrapping_add(4))
    } else {
        0.0
    };
    let phase = phase0 * h.f32_at(k::PHASE_SCALE);
    h.put_f32(at(slot::PHASE), phase);
    let reach = clamp(h.f32_at(at(slot::LENGTH)) * h.f32_at(k::CLOSE_SCALE), 0.0, h.f32_at(k::MAX_STEP));
    h.put_f32(at(slot::LENGTH), reach);

    let c = [h.f32_at(at(slot::VECTOR)), h.f32_at(at(slot::VECTOR + 4)), h.f32_at(at(slot::VECTOR + 8))];
    let mut fpu = Fpu::new();
    fpu.ld(phase.to_bits());
    fpu.unary(unary_op::SIN);
    let dot = (c[2] * dz + c[1] * dy) + c[0] * dx;
    let cy_dx = c[1] * dx;
    let sin = f32::from_bits(fpu.store(true));
    h.put_f32(at(slot::SCRATCH), sin);
    fpu.ld(h.read_u32(at(slot::PHASE)));
    fpu.unary(unary_op::COS);
    let cos = f32::from_bits(fpu.store(true));
    h.put_f32(at(slot::PHASE), cos);
    let k = dot * (h.f32_at(ONE) - cos);
    let e1 = c[2] * dx - dz * c[0];
    let e2 = dy * c[0] - cy_dx;
    let x = (k * dx + c[0] * cos) - (c[1] * dz - c[2] * dy) * sin;
    let y = (dy * k + c[1] * cos) - e1 * sin;
    let z = (dz * k + c[2] * cos) - e2 * sin;
    let reach = h.f32_at(at(slot::LENGTH));
    let p = |h: &H, i: u32| h.f32_at(at(slot::POINT + 4 * i));
    let (px, py, pz) = (p(h, 0), p(h, 1), p(h, 2));
    h.put_f32(out, x * reach + px);
    h.put_f32(out.wrapping_add(4), y * reach + py);
    h.put_f32(out.wrapping_add(8), z * reach + pz);
}

/// The wander (`f8c02`..`f8d87`): the point drifts by two noise draws,
/// by an amount that grows with the body's distance from it.
async fn wander<H: TargetHost>(h: &mut H, at: impl Fn(u32) -> u32, out: u32, body: u32, object: u32) {
    let mut fpu = Fpu::new();
    let bp = |h: &H, i: u32| h.read_u32(body.wrapping_add(body::POSITION + 4 * i));
    let pt = |h: &H, i: u32| h.read_u32(at(slot::POINT + 4 * i));
    for i in 0..3 {
        fpu.ld(bp(h, i));
        fpu.op_mem(arith_op::SUB, pt(h, i));
    }
    root_of_squares(&mut fpu);
    let distance = fpu.store(true);
    h.write_u32(at(slot::SCRATCH), distance);
    let mut fpu = Fpu::new();
    fpu.ld(h.read_u32(k::FAR));
    fpu.ld(distance);
    let far = fpu.above();
    let max = h.f32_at(k::MAX_STEP);
    let distance = f32::from_bits(distance);
    // `jbe` after `comiss distance, max`.
    let amplitude = if far {
        h.f32_at(k::FAR_CAP)
    } else if !(distance > max) {
        0.0
    } else {
        let v = (distance - max) * h.f32_at(k::FAR_SCALE);
        if 0.0 > v {
            0.0
        } else if v > h.f32_at(k::FAR_CAP) {
            h.f32_at(k::FAR_CAP)
        } else {
            v
        }
    };
    h.put_f32(at(slot::LENGTH), amplitude);

    // Two noise draws, keyed by the object's salt and the clock.
    let clock = h.read_u32(CLOCK);
    let count = h.read_u32(clock.wrapping_add(8));
    let rate = h.f32_at(clock.wrapping_add(4));
    let salt = (object as i32) >> 16;
    let first = (count as i32).wrapping_add(salt.wrapping_mul(3)) as u32 & 0xffff;
    let second = (salt.wrapping_mul(7).wrapping_add(count as i32)) as u32 & 0xffff;
    let t1 = (first as i32 as f32) * rate;
    h.put_f32(at(slot::SCRATCH), t1);
    let t2 = (second as i32 as f32) * rate * h.f32_at(k::NOISE_SCALE);
    let n1 = h.noise(NOISE_CHANNEL, t2).await * h.f32_at(k::NOISE_A);
    h.put_f32(at(slot::PHASE), n1);
    let n2 = h.noise(NOISE_CHANNEL, h.f32_at(at(slot::SCRATCH)) * h.f32_at(k::NOISE_SCALE)).await * h.f32_at(k::NOISE_B);
    let v = h.f32_at(k::NOISE_BIAS) - n2;
    h.put_f32(at(slot::NOISE), v);

    // `cos v`, `cos n1`, `sin n1`, `sin v` on the stack, as retail has it.
    let mut fpu = Fpu::new();
    fpu.ld(v.to_bits());
    fpu.unary(unary_op::COS);
    fpu.ld(n1.to_bits());
    fpu.unary(unary_op::COS);
    fpu.mul_st(1);
    fpu.ld(n1.to_bits());
    fpu.unary(unary_op::SIN);
    fpu.mul_st(2);
    let y_term = fpu.store(true);
    fpu.ld(v.to_bits());
    fpu.unary(unary_op::SIN);
    let z_term = fpu.store(true);
    fpu.op_mem(arith_op::MUL, amplitude.to_bits());
    fpu.op_mem(arith_op::ADD, h.read_u32(at(slot::POINT)));
    let x_out = fpu.store(true);
    fpu.drop_top();
    h.write_u32(out, x_out);
    let mut fpu = Fpu::new();
    fpu.ld(y_term);
    fpu.op_mem(arith_op::MUL, amplitude.to_bits());
    fpu.op_mem(arith_op::ADD, h.read_u32(at(slot::POINT + 4)));
    let y_out = fpu.store(true);
    h.write_u32(out.wrapping_add(4), y_out);
    let mut fpu = Fpu::new();
    fpu.ld(z_term);
    fpu.op_mem(arith_op::MUL, amplitude.to_bits());
    fpu.op_mem(arith_op::ADD, h.read_u32(at(slot::POINT + 8)));
    let z_out = fpu.store(true);
    h.write_u32(out.wrapping_add(8), z_out);
}

#[cfg(test)]
mod tests;
