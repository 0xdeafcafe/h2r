//! The biped's state 3 turn `e3910` as a typed kernel
//! (docs/engine/sim-world/sim-world-design.md, slice K3), transcribed from
//! the disassembly: the body's forward (`+70`) and up (`+7c`) turned about
//! its angular velocity (`+94`) by the angle the velocity sweeps in a tick.
//! The length and the angle's sine and cosine run on the `x87` model under
//! the game's control word ([`Fpu`]); the rest is scalar SSE ([`Sse`]) in
//! retail's operand order, every intermediate read back from guest memory
//! where retail reads it.
//!
//! `e3910 (object: eax)`; `ret 0`. With the velocity's length `n` (its
//! `fsqrt`, stored as a float; 0 when `|n|` is below `[45dbdc]`) and the
//! unit axis `a`, the angle is `n * dt` (the tick record's `+4`). The
//! forward `f` becomes `f cos + a (a.f)(1 - cos) - (f x a) sin`
//! (Rodrigues' rotation), normalised (`30bf0`); the up turns the same way
//! and is then rebuilt as `f x (u x f)`, normalised. An up of length 0
//! resets both to the constant vectors `[4687a8]` and `[4687b0]`.
//!
//! The frame is `0x24` bytes of locals and two saved registers: `A` is
//! `ESP` after them, and a retail `[esp + x]` is `A + x`.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use x87::abi::arith_op;

use crate::callout::Callout;
use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;

/// Bytes of the frame below the entry's `ESP`.
pub const FRAME_BYTES: u32 = 0x2c;

/// The guest function, globals and constants.
pub mod addr {
    pub const NORMALIZE: u32 = 0x0003_0bf0;
    /// The tick record's pointer; `+4` is the tick's seconds.
    pub const TICK: u32 = 0x0051_0c54;
    /// The pointers to the forward and up a degenerate turn resets to.
    pub const RESET_FORWARD: u32 = 0x0046_87a8;
    pub const RESET_UP: u32 = 0x0046_87b0;
    /// `1.0`, the smallest length that turns and `0.0`.
    pub const K_ONE: u32 = 0x0045_dbc0;
    pub const K_SMALL: u32 = 0x0045_dbdc;
    pub const K_ZERO: u32 = 0x0045_dbd8;
}
use addr::*;

/// `e3910 (object: eax)`; `entry` is the callee's `ESP` at its first
/// instruction.
pub async fn state3_turn<H: Callout>(h: &mut H, entry: u32, object: u32) {
    let a = entry.wrapping_sub(FRAME_BYTES);
    h.enter(a);
    let l = move |o: u32| a.wrapping_add(o);
    let body = h.body(Datum(object));

    // The axis: the velocity at `A + 14`, its length at `A + 8`.
    let v = body.wrapping_add(0x94);
    let (vx, vy, vz) = (h.read_u32(v), h.read_u32(v.wrapping_add(4)), h.read_u32(v.wrapping_add(8)));
    h.write_u32(l(0x1c), vz);
    let mut f = Fpu::new();
    f.ld(h.read_u32(l(0x1c)));
    f.op_mem(arith_op::MUL, h.read_u32(l(0x1c)));
    h.write_u32(l(0x18), vy);
    f.ld(h.read_u32(l(0x18)));
    h.write_u32(l(0x14), vx);
    f.op_mem(arith_op::MUL, h.read_u32(l(0x18)));
    let one = h.f32_at(K_ONE);
    let mut z = h.f32_at(l(0x1c));
    let mut y = h.f32_at(l(0x18));
    f.faddp();
    f.ld(h.read_u32(l(0x14)));
    f.op_mem(arith_op::MUL, h.read_u32(l(0x14)));
    f.faddp();
    f.sqrt();
    let n = f.store(false);
    h.write_u32(l(8), n);
    f.abs();
    f.ld(h.read_u32(K_SMALL));
    let still = f.above();
    f.drop_top();
    let mut s = Sse::new();
    let x;
    if still {
        x = h.f32_at(l(0x14));
        h.put_f32(l(8), 0.0);
    } else {
        let inv = s.div(one, h.f32_at(l(8)));
        x = s.mul(inv, h.f32_at(l(0x14)));
        y = s.mul(y, inv);
        z = s.mul(z, inv);
        h.put_f32(l(0x14), x);
        h.put_f32(l(0x18), y);
        h.put_f32(l(0x1c), z);
    }

    // The angle, its cosine at `A + 8`, its sine at `A + c` and `1 - cos`
    // at `A + 10`.
    f.ld(h.read_u32(l(8)));
    f.op_mem(arith_op::MUL, h.read_u32(h.read_u32(TICK).wrapping_add(4)));
    let f2z = h.f32_at(body.wrapping_add(0x78));
    let f1x = h.f32_at(body.wrapping_add(0x74));
    let fw = body.wrapping_add(0x70);
    let fw4 = fw.wrapping_add(4);
    let fw8 = fw.wrapping_add(8);
    f.ld_st(0);
    let f2z = s.mul(f2z, z);
    f.cos();
    let f1x = s.mul(f1x, x);
    let c = f.store(true);
    h.write_u32(l(8), c);
    let c = h.f32_at(l(8));
    f.sin();
    let omc = s.sub(one, c);

    // The forward.
    let t = s.mul(h.f32_at(fw), x);
    let t = s.add(t, f2z);
    let u = s.mul(h.f32_at(fw4), y);
    let t = s.add(t, u);
    let f2 = h.f32_at(fw8);
    let d = s.mul(t, omc);
    let f2x = s.mul(f2, x);
    h.put_f32(l(0x10), omc);
    let zf0 = s.mul(z, h.f32_at(fw));
    let c1 = s.sub(f2x, zf0);
    let yf0 = s.mul(y, h.f32_at(fw));
    let c2 = s.sub(yf0, f1x);
    let f0c = s.mul(h.f32_at(fw), c);
    let dx = s.mul(d, x);
    let f2 = h.f32_at(fw8);
    let n0 = s.add(f0c, dx);
    let f1z = s.mul(h.f32_at(fw4), z);
    let f2y = s.mul(f2, y);
    let c0 = s.sub(f1z, f2y);
    let yd = s.mul(y, d);
    let zd = s.mul(z, d);
    let sin = f.store(true);
    h.write_u32(l(0xc), sin);
    let sin = h.f32_at(l(0xc));
    let t = s.mul(c0, sin);
    let n0 = s.sub(n0, t);
    let c = h.f32_at(l(8));
    h.put_f32(fw, n0);
    let n1 = s.mul(h.f32_at(fw4), c);
    let c1 = s.mul(c1, sin);
    let n1 = s.add(n1, yd);
    let n1 = s.sub(n1, c1);
    let n2 = s.mul(h.f32_at(fw8), c);
    let n2 = s.add(n2, zd);
    let c2 = s.mul(c2, sin);
    let n2 = s.sub(n2, c2);
    h.put_f32(fw4, n1);
    h.put_f32(fw8, n2);
    h.call("biped state 3 turn normalise 30bf0", GuestCall::new(NORMALIZE).eax(fw)).await;

    // The up, turned the same way (its words at `A + 20`).
    let z = h.f32_at(l(0x1c));
    let up = body.wrapping_add(0x7c);
    let (u0, u1, u2) = (h.read_u32(up), h.read_u32(up.wrapping_add(4)), h.read_u32(up.wrapping_add(8)));
    h.write_u32(l(0x28), u2);
    let u2f = h.f32_at(l(0x28));
    h.write_u32(l(0x24), u1);
    let u1f = h.f32_at(l(0x24));
    h.write_u32(l(0x20), u0);
    let t = s.mul(u2f, z);
    let y = h.f32_at(l(0x18));
    let u0f = h.f32_at(l(0x20));
    let x = h.f32_at(l(0x14));
    let u = s.mul(u1f, y);
    let t = s.add(t, u);
    let u = s.mul(u0f, x);
    let t = s.add(t, u);
    let d = s.mul(t, h.f32_at(l(0x10)));
    let u2x = s.mul(u2f, x);
    let zu0 = s.mul(z, u0f);
    let c1 = s.sub(u2x, zu0);
    let yu0 = s.mul(y, u0f);
    let u0c = s.mul(u0f, h.f32_at(l(8)));
    let u1x = s.mul(u1f, x);
    let c2 = s.sub(yu0, u1x);
    let dx = s.mul(d, x);
    let u2b = h.f32_at(l(0x28));
    let n0 = s.add(dx, u0c);
    let u1z = s.mul(h.f32_at(l(0x24)), z);
    let u2y = s.mul(u2b, y);
    let yd = s.mul(y, d);
    let zd = s.mul(z, d);
    let u2c = h.f32_at(l(0x28));
    let c0 = s.sub(u1z, u2y);
    let c0 = s.mul(c0, h.f32_at(l(0xc)));
    let c = h.f32_at(l(8));
    let n0 = s.sub(n0, c0);
    let u1c = h.f32_at(l(0x24));
    let u2c = s.mul(u2c, c);
    let n2 = s.add(zd, u2c);
    let g1 = h.f32_at(fw4);
    let u1c = s.mul(u1c, c);
    let n1 = s.add(yd, u1c);
    let sin = h.f32_at(l(0xc));
    let c2 = s.mul(c2, sin);
    let n2 = s.sub(n2, c2);
    let g0n2 = s.mul(h.f32_at(fw), n2);
    let c1 = s.mul(c1, sin);
    let n1 = s.sub(n1, c1);

    // `p = f x n` (`p0`, `p2`, `p1` in retail's order), then the up
    // `q = p x f` (`q2`, `q1`, `q0`), over the normalised forward.
    let g2 = h.f32_at(fw8);
    let t = s.mul(g1, n2);
    let g0 = h.f32_at(fw);
    let u = s.mul(g2, n1);
    let p0 = s.sub(t, u);
    let g2 = h.f32_at(fw8);
    let t = s.mul(g0, n1);
    let g1 = h.f32_at(fw4);
    let u = s.mul(g1, n0);
    let p2 = s.sub(t, u);
    let t = s.mul(g2, n0);
    let g2b = h.f32_at(fw8);
    let p1 = s.sub(t, g0n2);
    let g0 = h.f32_at(fw);
    let t = s.mul(p0, h.f32_at(fw4));
    let u = s.mul(g0, p1);
    let q2 = s.sub(t, u);
    let g0 = h.f32_at(fw);
    let w = s.mul(g2b, p0);
    let g2 = h.f32_at(fw8);
    let t = s.mul(g0, p2);
    let u = s.mul(p2, h.f32_at(fw4));
    let v = s.mul(g2, p1);
    let q1 = s.sub(t, w);
    let q0 = s.sub(v, u);
    h.put_f32(up, q0);
    h.put_f32(up.wrapping_add(4), q1);
    h.put_f32(up.wrapping_add(8), q2);
    let length = h.call("biped state 3 turn normalise 30bf0", GuestCall::new(NORMALIZE).eax(up)).await.xmm0 as u32;

    // `ucomiss; lahf; test ah, 44h; jp`: only an up of length exactly 0 resets.
    if !s.differs(f32::from_bits(length), h.f32_at(K_ZERO)) {
        let forward = h.read_u32(RESET_FORWARD);
        for i in 0..3 {
            let w = h.read_u32(forward.wrapping_add(4 * i));
            h.write_u32(fw.wrapping_add(4 * i), w);
        }
        let reset = h.read_u32(RESET_UP);
        for i in 0..3 {
            let w = h.read_u32(reset.wrapping_add(4 * i));
            h.write_u32(up.wrapping_add(4 * i), w);
        }
    }
}
