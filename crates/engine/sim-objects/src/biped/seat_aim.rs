//! `df380 (eax object; stack: point, from, arg)`, `ret 0xc`: the biped's
//! seat aim pull, as a kernel over a [`Callout`] host, transcribed from
//! `h2 disasm` (docs/engine/sim-bridge/lifted-to-rust-map.md, "Biped
//! leaves"). Its callees are guest calls at retail's `ESP` (`E-38`) and
//! registers; the arc cosine `322bd8` takes and leaves `st(0)`, and its
//! answer is subtracted on the x87 model (53-bit precision) as retail does.

use guest_layout::Datum;
use guest_layout::entry::{GuestCall, f80_from_f32};
use x87::abi::arith_op;

use crate::callout::Callout;
use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;

/// `df380`'s frame (`sub esp, 28h` and four pushes).
pub const FRAME: u32 = 0x38;

/// The image's words and the guest callees, by address.
pub mod addr {
    /// `a74c0 (edi arg)`: called on entry and on the way out.
    pub const A74C0: u32 = 0x000a_74c0;
    /// `322bd8 (st0) -> st0`: the arc cosine.
    pub const ACOS: u32 = 0x0032_2bd8;
    /// `17ca10 (eax 5, xmm0) -> xmm0`: the curve.
    pub const CURVE: u32 = 0x0017_ca10;
    /// `de080 (ecx, edx, esi, edi)`: the look basis.
    pub const BASIS: u32 = 0x000d_e080;
    /// The height the arc cosine starts below, its constant, one and zero.
    pub const K_HIGH: u32 = 0x0045_dbcc;
    pub const K_ACOS: u32 = 0x0041_23ec;
    pub const K_ONE: u32 = 0x0045_dbc0;
    pub const K_ZERO: u32 = 0x0045_dbd8;
}

/// `df380`. `e` is the entry `ESP`; `point` (`E+4`) is pulled, `from`
/// (`E+8`) is the vector whose height (`+8`) picks the weight, `arg`
/// (`E+c`) goes in `edi` to `a74c0` and in `esi` to `de080`. Answers the
/// last `a74c0`'s `eax`, which no caller reads.
///
/// With `D+228` above `D+224`: the weight is `[4123ec]` at or below the
/// height `[45dbcc]`, `[4123ec]` less the arc cosine of minus the height
/// below 0, else 0; less `D+224`, over the span, clamped to 0 to 1, then
/// curved by `17ca10`. A positive weight on a unit whose byte `+3c8` is
/// set pulls `point` toward the body's targets `+3cc`..`+3d4` (the first
/// at least `D+238`) across the basis `de080` gives, by `D+22c`, `D+230`
/// and `D+234`.
pub async fn seat_aim<H: Callout>(h: &mut H, e: u32, object: u32, point: u32, from: u32, arg: u32) -> u32 {
    let mut s = Sse::new();
    let at = |off: u32| e.wrapping_sub(FRAME).wrapping_add(off);
    let body = h.body(Datum(object));
    let tag = h.read_u32(body);
    let def = h.definition(tag);
    h.write_u32(at(0x14), body);
    let g = GuestCall::new(addr::A74C0)
        .eax(h.read_u32(guest_layout::points::TAG_ENTRIES.base))
        .ecx(h.read_u32(h.read_u32(guest_layout::points::OBJECTS.base).wrapping_add(0x44)))
        .edx((tag & 0xffff) << 4)
        .ebx(def)
        .esi(from)
        .edi(arg);
    h.call("biped seat aim a74c0", g).await;
    let fd = |h: &H, off: u32| h.f32_at(def.wrapping_add(off));
    if s.above(fd(h, 0x228), fd(h, 0x224)) {
        let span = s.sub(fd(h, 0x228), fd(h, 0x224));
        h.write_u32(at(0x18), span.to_bits());
        let z = h.f32_at(from.wrapping_add(8));
        let mut t = if !s.below(h.f32_at(addr::K_HIGH), z) {
            h.f32_at(addr::K_ACOS)
        } else if s.above(0.0, z) {
            let g = GuestCall::new(addr::ACOS).ebx(def).esi(from).edi(arg).st(f80_from_f32(-z));
            let r = h.call("biped seat aim acos 322bd8", g).await;
            let mut f = Fpu::new();
            f.ld_f80(r.st0.unwrap_or_else(|| panic!("biped seat aim: 322bd8 left nothing in st(0)")));
            f.op_mem(arith_op::SUBR, h.read_u32(addr::K_ACOS));
            let v = f.store(true);
            h.write_u32(at(0x10), v);
            f32::from_bits(v)
        } else {
            0.0
        };
        t = s.sub(t, fd(h, 0x224));
        t = s.div(t, span);
        if s.above(0.0, t) {
            t = 0.0;
        } else {
            let one = h.f32_at(addr::K_ONE);
            if s.above(t, one) {
                t = one;
            }
        }
        let g = GuestCall::new(addr::CURVE).eax(5).ebx(def).esi(from).edi(arg).xmm0(u128::from(t.to_bits()));
        let r = h.call("biped seat aim curve 17ca10", g).await;
        let w = f32::from_bits(r.xmm0 as u32);
        h.write_u32(at(0x10), w.to_bits());
        if s.above(w, h.f32_at(addr::K_ZERO)) && h.read_u8(body.wrapping_add(0x3c8)) != 0 {
            pull(h, &mut s, at, r.eax, body, def, point, from, arg, w).await;
        }
    }
    let g = GuestCall::new(addr::A74C0).ebx(def).esi(from).edi(arg);
    h.call("biped seat aim a74c0", g).await.eax
}

/// The pull from `df482`: the basis at `S+18` (two words) and `S+20`
/// (three), then `point` moved.
#[allow(clippy::too_many_arguments)]
async fn pull<H: Callout>(
    h: &mut H,
    s: &mut Sse,
    at: impl Fn(u32) -> u32,
    eax: u32,
    body: u32,
    def: u32,
    point: u32,
    from: u32,
    arg: u32,
    w: f32,
) {
    let eax = (eax & !0xff) | u32::from(h.read_u8(body.wrapping_add(0x3c8)));
    let g = GuestCall::new(addr::BASIS).eax(eax).ecx(at(0x18)).edx(from).ebx(def).esi(arg).edi(at(0x20));
    h.call("biped seat aim basis de080", g).await;
    let fd = |h: &H, off: u32| h.f32_at(def.wrapping_add(off));
    let pos = body.wrapping_add(i32::from(h.read_u16(body.wrapping_add(0x116)) as i16) as u32).wrapping_add(0x28);
    let (u0, u1) = (h.f32_at(at(0x18)), h.f32_at(at(0x1c)));
    let p = |i: u32| point.wrapping_add(4 * i);
    let d2 = s.sub(h.f32_at(p(2)), h.f32_at(pos.wrapping_add(8)));
    let d0 = s.sub(h.f32_at(p(0)), h.f32_at(pos));
    let d1 = s.sub(h.f32_at(p(1)), h.f32_at(pos.wrapping_add(4)));
    h.write_u32(at(0x34), d2.to_bits());
    let x4 = s.mul(u1, d1);
    let x0 = s.mul(u0, d0);
    let x4 = s.add(x4, x0);
    let (w0, w1) = (h.f32_at(at(0x20)), h.f32_at(at(0x24)));
    let x5 = s.mul(w1, d1);
    let x3 = s.mul(w0, d0);
    let x5 = s.add(x5, x3);
    let target = [0u32, 4, 8].map(|o| h.read_u32(body.wrapping_add(0x3cc + o)));
    for (i, v) in target.iter().enumerate() {
        h.write_u32(at(0x20 + 4 * i as u32), *v);
    }
    let mut g0 = f32::from_bits(target[0]);
    if !s.above(g0, fd(h, 0x238)) {
        g0 = fd(h, 0x238);
    }
    let x2 = s.sub(g0, x4);
    let x4 = s.sub(f32::from_bits(target[1]), x5);
    let k2 = s.mul(fd(h, 0x22c), x2);
    let k2 = s.mul(k2, w);
    let k3 = s.mul(fd(h, 0x230), x4);
    let k3 = s.mul(k3, w);
    let y = s.mul(w1, k3);
    let y6 = s.mul(u1, k2);
    let y = s.add(y, y6);
    let y = s.add(y, h.f32_at(p(1)));
    h.write_u32(p(1), y.to_bits());
    let z = h.f32_at(p(2));
    let x5 = s.sub(f32::from_bits(target[2]), d2);
    let k4 = s.mul(fd(h, 0x234), x5);
    let k4 = s.mul(k4, w);
    let x1 = s.mul(w0, k3);
    let x7 = s.mul(u0, k2);
    let x1 = s.add(x1, x7);
    let x1 = s.add(x1, h.f32_at(p(0)));
    let z = s.add(z, k4);
    h.write_u32(p(0), x1.to_bits());
    h.write_u32(p(2), z.to_bits());
}
