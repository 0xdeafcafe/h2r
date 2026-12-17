//! The vehicle physics type `f1cd0` (`VEHICLE_TREAD_UPDATE`, the jump
//! table's `f007f`: type 0, the tank's treads), as a typed kernel
//! (docs/engine/sim-objects/object-update-bodies-units.md,
//! "Slice 10 body"), transcribed from `h2 disasm`.
//!
//! `f1cd0 (ebx: object; stack: buffer)`; `ret 4`. The speed (the length of
//! the body's velocity `+1b0`, on the x87 under 53-bit precision), at most
//! 1, drives the engine (`f1740`, then `f1950`, which moves the engine
//! speed `+378` through the gears `+38b`); the gear's power (`f14f0`, times
//! `+378`) splits between the treads by the steering `+358` over the
//! definition's turn limit `+22c`. Each contact (`+b9c`, `d8h` apart) takes
//! its side's tread speed by parity, left on even, right on odd. The tread
//! travels `+368` and `+36c` move by the speeds over the step and wrap at
//! the definition's `+20c` (the CRT's `fmod`), else are zero. The tail is
//! the contact solver ([`super::solve`], with `f5e00`'s fraction) and the
//! two callees after it.
//!
//! Every other guest callee stays one [`Callout`] with the registers and
//! stack arguments retail sets (the names in [`addr`]); `fmod` takes its
//! operands on the x87 stack and answers in `st(0)`. The frame is
//! retail's: `a` below is `ESP` after the three saved registers, a retail
//! `[esp + x]` there is `a + x`, and `a + 20` is the stack argument's slot,
//! which retail reuses for the `fmod` operand. Each op runs on the game's
//! SSE ([`Sse`]) in retail's operand order, the x87 sequences on [`Fpu`].
//! No value lives in a register across a callee.

use guest_layout::Datum;
use guest_layout::entry::{GuestCall, f80_from_f32};
use x87::abi::arith_op;

use crate::callout::Callout;
use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;

/// Bytes of the frame below the entry's `ESP`: `10h` of locals and three
/// saved registers.
pub const FRAME_BYTES: u32 = 0x1c;

/// The guest functions and globals.
pub mod addr {
    /// `f1740 (eax: object; stack: speed) -> eax`; `ret 4`: the engine's
    /// load.
    pub const ENGINE_LOAD: u32 = 0x000f_1740;
    /// `f1950 (stack: object, speed, load)`; `ret 0Ch`: the engine and
    /// gears (`+378`, `+38b`).
    pub const ENGINE: u32 = 0x000f_1950;
    /// `f14f0 (ecx: object, ax: gear) -> xmm0`: the gear's power.
    pub const GEAR_POWER: u32 = 0x000f_14f0;
    /// `f5e00 (eax: object) -> xmm0`: the solver's fraction.
    pub const FRACTION: u32 = 0x000f_5e00;
    /// `f1c80 (eax: object, edx: buffer)`: the contacts' summary.
    pub const CONTACTS: u32 = 0x000f_1c80;
    /// `f5ee0 (eax: object)`: the after-step.
    pub const AFTER: u32 = 0x000f_5ee0;
    /// The CRT's `_CIfmod` (`st(1)` over `st(0)`, both popped).
    pub const FMOD: u32 = 0x0037_3b6a;
    /// The clock record's pointer (its step at `+4`).
    pub const CLOCK: u32 = 0x0051_0c54;
    /// The floor under the turn limit and the wrap length.
    pub const K_FLOOR: u32 = 0x0045_dc70;
    /// `1.0`.
    pub const K_ONE: u32 = 0x0045_dbc0;
}
use addr::*;

/// `fmod(dividend, divisor)` through the CRT, both loaded with `fld dword`:
/// its answer stored with `fstp dword`, and the `eax` the CRT leaves.
pub(super) async fn fmod<H: Callout>(h: &mut H, what: &'static str, dividend: u32, divisor: u32) -> (u32, u32) {
    let c = GuestCall::new(FMOD).st(f80_from_f32(f32::from_bits(dividend))).st(f80_from_f32(f32::from_bits(divisor)));
    let r = h.call(what, c).await;
    let mut f = Fpu::new();
    f.ld_f80(r.st0.unwrap_or_else(|| panic!("vehicle physics: {what} left nothing in st(0)")));
    (f.store(true), r.eax)
}

/// `f1cd0`; `entry` is the callee's `ESP` at its first instruction. The
/// answer is the `eax` retail leaves (`f5ee0`'s; no caller reads it).
#[allow(clippy::too_many_lines)]
pub async fn f1cd0<H: Callout>(h: &mut H, entry: u32, object: u32, buffer: u32) -> u32 {
    let a = entry.wrapping_sub(FRAME_BYTES);
    h.enter(a);
    let l = move |o: u32| a.wrapping_add(o);
    let mut s = Sse::new();
    let mut f = Fpu::new();
    let zero = 0.0f32;

    let step = h.f32_at(h.read_u32(CLOCK).wrapping_add(4));
    let body = h.read_u32(h.header(Datum(object)).wrapping_add(8));
    let def = h.definition(h.read_u32(body));

    // The speed: `|+1b0|` on the x87, stored as `f32`.
    f.ld(h.read_u32(body.wrapping_add(0x1b8)));
    f.ld(h.read_u32(body.wrapping_add(0x1b4)));
    f.ld(h.read_u32(body.wrapping_add(0x1b0)));
    f.ld_st(0);
    f.op_st(arith_op::MUL, 0, 1);
    f.ld_st(2);
    f.op_st(arith_op::MUL, 0, 3);
    f.faddp();
    f.ld_st(3);
    f.op_st(arith_op::MUL, 0, 4);
    f.faddp();
    f.sqrt();
    f.store_st(3, true);
    f.drop_top();
    f.drop_top();
    h.put_f32(l(0x14), step);
    h.write_u32(l(0x10), f.store(true));

    // The steering over the turn limit (at least the floor), and the speed
    // at most 1 (twice, at `a + c` and `a + 10`).
    let floor = h.f32_at(K_FLOOR);
    let limit = h.f32_at(def.wrapping_add(0x22c));
    let limit = if s.above(floor, limit) { floor } else { limit };
    let ratio = s.div(h.f32_at(body.wrapping_add(0x358)), limit);
    let one = h.f32_at(K_ONE);
    h.put_f32(l(0x18), ratio);
    let speed = h.f32_at(l(0x10));
    h.put_f32(l(0xc), one);
    if !s.above(speed, one) {
        h.put_f32(l(0xc), speed);
    }
    h.put_f32(l(0x10), one);
    if !s.above(speed, one) {
        h.put_f32(l(0x10), speed);
    }

    let raw = h.read_u32(l(0xc));
    // At f1da4/f1db0 ESI still holds the body and EDI the byte
    // displacement in the array of 12-byte headers (f1cf0..f1cf6).
    let offset = (object & 0xffff) * 12;
    let load = h.call("tread engine load f1740", GuestCall::new(ENGINE_LOAD).eax(object).esi(body).args([raw])).await;
    let raw = h.read_u32(l(0x10));
    let engine = h.call("tread engine f1950", GuestCall::new(ENGINE).edi(offset).args([object, raw, load.eax])).await;

    // The gear's power (none without a gear) and its size.
    let gear = h.read_u8(body.wrapping_add(0x38b)) as i8 as i16 as u16;
    let (power, size) = if gear == 0xffff {
        (zero, zero)
    } else {
        let ax = (engine.eax & 0xffff_0000) | u32::from(gear);
        let r = h.call("tread gear power f14f0", GuestCall::new(GEAR_POWER).ecx(object).eax(ax)).await;
        let body = h.read_u32(h.header(Datum(object)).wrapping_add(8));
        let power = s.mul(f32::from_bits(r.xmm0 as u32), h.f32_at(body.wrapping_add(0x378)));
        let size = if s.below(power, zero) { s.sub(zero, power) } else { power };
        (power, size)
    };

    // The treads' speeds: `(1 - |r|) p - |p| r` on the left, `+ |p| r` on
    // the right.
    let ratio = h.f32_at(l(0x18));
    let ratio_size = if s.below(ratio, zero) { s.sub(zero, ratio) } else { ratio };
    let turning = s.below(ratio, zero);
    let one = h.f32_at(K_ONE);
    let turn = s.mul(size, ratio);
    let left = {
        let rest = s.sub(one, ratio_size);
        let drive = s.mul(rest, power);
        s.sub(drive, turn)
    };
    let ratio_size = if turning { s.sub(zero, ratio) } else { ratio };
    let right = {
        let rest = s.sub(one, ratio_size);
        let drive = s.mul(rest, power);
        s.add(drive, turn)
    };
    h.put_f32(l(0x18), right);
    if h.read_u32(h.read_u32(buffer.wrapping_add(4)).wrapping_add(0x44)) as i32 > 0 {
        let mut i = 0u32;
        let mut at = buffer.wrapping_add(0xb9c);
        loop {
            h.put_f32(at, if i & 1 != 0 { right } else { left });
            i = i.wrapping_add(1);
            at = at.wrapping_add(0xd8);
            if i as i32 >= h.read_u32(h.read_u32(buffer.wrapping_add(4)).wrapping_add(0x44)) as i32 {
                break;
            }
        }
    }

    // The left tread's travel `+368`, wrapped.
    let travel = {
        let p = s.mul(left, h.f32_at(l(0x14)));
        s.add(p, h.f32_at(body.wrapping_add(0x368)))
    };
    h.put_f32(body.wrapping_add(0x368), travel);
    let wrap = h.f32_at(def.wrapping_add(0x20c));
    let (left_travel, right) = if s.above(wrap, h.f32_at(K_FLOOR)) {
        let v = if s.above(travel, zero) { travel } else { s.add(travel, wrap) };
        h.put_f32(l(0x20), v);
        let (dividend, divisor) = (h.read_u32(l(0x20)), h.read_u32(def.wrapping_add(0x20c)));
        let (r, _) = fmod(h, "tread fmod 373b6a", dividend, divisor).await;
        h.write_u32(l(0x20), r);
        (h.f32_at(l(0x20)), h.f32_at(l(0x18)))
    } else {
        (zero, right)
    };

    // The right tread's travel `+36c`, wrapped.
    let travel = {
        let p = s.mul(right, h.f32_at(l(0x14)));
        s.add(p, h.f32_at(body.wrapping_add(0x36c)))
    };
    h.put_f32(body.wrapping_add(0x368), left_travel);
    h.put_f32(body.wrapping_add(0x36c), travel);
    let wrap = h.f32_at(def.wrapping_add(0x20c));
    let right_travel = if s.above(wrap, h.f32_at(K_FLOOR)) {
        let v = if s.above(travel, zero) { travel } else { s.add(travel, wrap) };
        h.put_f32(l(0x20), v);
        let (dividend, divisor) = (h.read_u32(l(0x20)), h.read_u32(def.wrapping_add(0x20c)));
        let (r, _) = fmod(h, "tread fmod 373b6a", dividend, divisor).await;
        h.write_u32(l(0x20), r);
        h.f32_at(l(0x20))
    } else {
        zero
    };
    h.put_f32(body.wrapping_add(0x36c), right_travel);

    // The solver (`push 0; push 0`, `f5e00`'s fraction, the buffer, the
    // object), then the two callees after it.
    let fraction = h.call("tread fraction f5e00", GuestCall::new(FRACTION).eax(object)).await;
    super::solve::pushed(h, a.wrapping_sub(0x18), [object, buffer, fraction.xmm0 as u32, 0, 0]).await;
    h.call("tread contacts f1c80", GuestCall::new(CONTACTS).eax(object).edx(buffer)).await;
    h.call("tread after f5ee0", GuestCall::new(AFTER).eax(object)).await.eax
}
