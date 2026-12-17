//! The vehicle physics type `f1f80` (`VEHICLE_WHEEL_UPDATE`, the jump
//! table's `f0090`: type 1, the jeep's wheels), as a typed kernel
//! (docs/engine/sim-objects/object-update-bodies-units.md,
//! "Slice 10 body"), transcribed from `h2 disasm`.
//!
//! `f1f80 (stack: object, buffer)`; `ret 8`. Half the steering angle
//! `+35c` gives a quaternion about z (`fcos`, `fsin` on the x87). After
//! `f5bf0`, the engine (`f1740` on the speed `+1b0`, then `f1950`) and the
//! gear's power (`f14f0`, times `+378`) give the wheels' spin, zero while
//! the engine byte `+384` over the step is under `[45dbbc]` or the flags
//! `+148` bit 1 is set (the wheels then also mark each contact's `+5b`).
//! Each contact (`+b38`, `d8h` apart) takes the spin at `+64`; a friction
//! point (the definition's rows at `[buffer+4]+48`, `4ch` each) with flag
//! bit 2 turns its basis by the steering (`141e10`, `142a60`), bit 3 by its
//! negative, any other copies the buffer's basis `+c`. The tail is the
//! contact solver ([`super::solve`], with `f5e00`'s fraction) and the two
//! callees after it; then the wheels' travels `+360` and (unless `+348`
//! bit 5) `+364` move by the spin over the step and wrap at the
//! definition's `+20c` (the CRT's `fmod`), else are zero.
//!
//! Every other guest callee stays one [`Callout`] with the registers and
//! stack arguments retail sets (the names in [`addr`] and
//! [`super::f1cd0::addr`]). The frame is retail's: `a` below is `ESP` after
//! the four saved registers, a retail `[esp + x]` there is `a + x`, and
//! `a + 44`, `a + 48` are the stack arguments' slots, which retail reuses.
//! Each op runs on the game's SSE ([`Sse`]) in retail's operand order, the
//! x87 sequences on [`Fpu`]. No value lives in a register across a callee.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use x87::abi::arith_op;

use crate::callout::Callout;
use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;

use super::f1cd0::addr::{AFTER, CLOCK, CONTACTS, ENGINE, ENGINE_LOAD, FRACTION, GEAR_POWER, K_FLOOR, K_ONE};
use super::f1cd0::fmod;

/// Bytes of the frame below the entry's `ESP`: `30h` of locals and four
/// saved registers.
pub const FRAME_BYTES: u32 = 0x40;

/// The guest functions and globals beyond [`super::f1cd0::addr`]'s.
pub mod addr {
    /// `f5bf0 (edx: object)`: the jeep's pre-step.
    pub const BEFORE: u32 = 0x000f_5bf0;
    /// `141e10 (eax: out, ecx: quaternion)`: the quaternion's matrix.
    pub const MATRIX: u32 = 0x0014_1e10;
    /// `142a60 (ecx: parent, edx: child; stack: out) -> eax`; `ret 4`.
    pub const COMPOSE: u32 = 0x0014_2a60;
    /// Half (the steering's scale) and the spin floor.
    pub const K_HALF: u32 = 0x0045_dbbc;
}
use addr::*;

/// `f1f80`; `entry` is the callee's `ESP` at its first instruction. The
/// answer is the `eax` retail leaves: the last callee's with `al` the
/// flags byte `+348` (no caller reads it).
#[allow(clippy::too_many_lines)]
pub async fn f1f80<H: Callout>(h: &mut H, entry: u32, object: u32, buffer: u32) -> u32 {
    let a = entry.wrapping_sub(FRAME_BYTES);
    h.enter(a);
    let l = move |o: u32| a.wrapping_add(o);
    let mut s = Sse::new();
    let mut f = Fpu::new();
    let zero = 0.0f32;

    // The steering's half angle: its cosine at `a + 20`, sine at `a + 1c`.
    let step = h.f32_at(h.read_u32(CLOCK).wrapping_add(4));
    let body = h.read_u32(h.header(Datum(object)).wrapping_add(8));
    f.ld(h.read_u32(body.wrapping_add(0x35c)));
    f.op_mem(arith_op::MUL, h.read_u32(K_HALF));
    let def = h.definition(h.read_u32(body));
    f.ld_st(0);
    f.cos();
    h.put_f32(l(0x28), step);
    h.write_u32(l(0x2c), def);
    h.write_u32(l(0x20), f.store(true));
    f.sin();
    h.write_u32(l(0x1c), f.store(true));
    h.call("wheel before f5bf0", GuestCall::new(BEFORE).edx(object)).await;

    // Coasting (`a + 13`): the engine byte over the step under the floor,
    // or the flags `+148` bit 1.
    let current = h.read_u32(h.header(Datum(object)).wrapping_add(8));
    let engine_byte = h.read_u8(current.wrapping_add(0x384));
    let coasting = engine_byte != 0 && {
        let k = h.f32_at(K_HALF);
        let t = s.mul(f32::from(engine_byte), h.f32_at(h.read_u32(CLOCK).wrapping_add(4)));
        s.above(k, t) || h.read_u8(current.wrapping_add(0x148)) & 2 != 0
    };
    h.write_u8(l(0x13), u8::from(coasting));

    // The engine on the speed's size.
    let speed = h.f32_at(body.wrapping_add(0x1b0));
    let size = if s.below(speed, zero) { s.sub(zero, h.f32_at(body.wrapping_add(0x1b0))) } else { speed };
    let raw = h.read_u32(body.wrapping_add(0x1b0));
    h.put_f32(l(0x18), size);
    // f1f9a..f1fa8 keeps the handle in EDI and the byte displacement
    // in the header array in ESI through the two engine calls.
    let offset = (object & 0xffff) * 12;
    let load = h.call("wheel engine load f1740", GuestCall::new(ENGINE_LOAD).eax(object).esi(offset).args([raw])).await;
    let raw = h.read_u32(l(0x18));
    let engine = h.call("wheel engine f1950", GuestCall::new(ENGINE).edi(object).args([object, raw, load.eax])).await;

    // The spin at `a + 18`: none while coasting or without a gear.
    if h.read_u8(l(0x13)) != 0 {
        h.put_f32(l(0x18), zero);
    } else {
        let gear = h.read_u8(body.wrapping_add(0x38b)) as i8 as i16 as u16;
        let spin = if gear == 0xffff {
            zero
        } else {
            let ax = (engine.eax & 0xffff_0000) | u32::from(gear);
            let r = h.call("wheel gear power f14f0", GuestCall::new(GEAR_POWER).ecx(object).eax(ax)).await;
            let current = h.read_u32(h.header(Datum(object)).wrapping_add(8));
            s.mul(f32::from_bits(r.xmm0 as u32), h.f32_at(current.wrapping_add(0x378)))
        };
        h.put_f32(l(0x18), spin);
    }

    // Each contact: the spin, the coasting mark and the friction point's
    // basis.
    let mut i = 0u32;
    h.write_u32(l(0x24), 0);
    if h.read_u32(h.read_u32(buffer.wrapping_add(4)).wrapping_add(0x44)) as i32 > 0 {
        let mut row = 0u32;
        h.write_u32(l(0x14), 0);
        let mut contact = buffer.wrapping_add(0xb38);
        loop {
            let rows = h.read_u32(h.read_u32(buffer.wrapping_add(4)).wrapping_add(0x48));
            let flags = h.read_u32(rows.wrapping_add(row).wrapping_add(4));
            let mark = h.read_u8(l(0x13));
            h.put_f32(contact.wrapping_add(0x64), h.f32_at(l(0x18)));
            if mark != 0 {
                h.write_u8(contact.wrapping_add(0x5b), 1);
            }
            let (steers, counter) = ((flags >> 2) & 1 != 0, (flags >> 3) & 1 != 0);
            if steers || counter {
                // The quaternion `(0, 0, +-sin, cos)` at `a + 30`, its
                // matrix at `contact - 24`, the basis composed in place.
                h.put_f32(l(0x30), zero);
                h.put_f32(l(0x34), zero);
                let sine = if steers { h.f32_at(l(0x1c)) } else { s.sub(zero, h.f32_at(l(0x1c))) };
                h.put_f32(l(0x38), sine);
                h.put_f32(l(0x3c), h.f32_at(l(0x20)));
                h.call("wheel steering matrix 141e10", GuestCall::new(MATRIX).eax(contact.wrapping_sub(0x24)).ecx(l(0x30)))
                    .await;
                let out = contact.wrapping_sub(0x28);
                for o in [0u32, 4, 8] {
                    h.put_f32(contact.wrapping_add(o), zero);
                }
                h.put_f32(out, h.f32_at(K_ONE));
                h.call(
                    "wheel steering compose 142a60",
                    GuestCall::new(COMPOSE).ecx(buffer.wrapping_add(8)).edx(out).args([out]),
                )
                .await;
            } else {
                for o in (0..0x24).step_by(4) {
                    h.write_u32(contact.wrapping_sub(0x24).wrapping_add(o), h.read_u32(buffer.wrapping_add(0xc + o)));
                }
            }
            i = i.wrapping_add(1);
            row = row.wrapping_add(0x4c);
            contact = contact.wrapping_add(0xd8);
            h.write_u32(l(0x24), i);
            h.write_u32(l(0x14), row);
            if i as i32 >= h.read_u32(h.read_u32(buffer.wrapping_add(4)).wrapping_add(0x44)) as i32 {
                break;
            }
        }
    }

    // The solver (`push 0; push 0`, `f5e00`'s fraction, the buffer, the
    // object), then the two callees after it.
    let fraction = h.call("wheel fraction f5e00", GuestCall::new(FRACTION).eax(object)).await;
    super::solve::pushed(h, a.wrapping_sub(0x18), [object, buffer, fraction.xmm0 as u32, 0, 0]).await;
    h.call("wheel contacts f1c80", GuestCall::new(CONTACTS).eax(object).edx(buffer)).await;
    let mut eax = h.call("wheel after f5ee0", GuestCall::new(AFTER).eax(object)).await.eax;

    // The wheels' travels: `+360`, then `+364` unless `+348` bit 5.
    let delta = s.mul(h.f32_at(l(0x18)), h.f32_at(l(0x28)));
    let def = h.read_u32(l(0x2c));
    for (at, last) in [(0x360u32, false), (0x364, true)] {
        if last {
            // `mov al, [ebx + 348h]; shr al, 5; test al, 1`.
            eax = (eax & !0xff) | u32::from(h.read_u8(body.wrapping_add(0x348)) >> 5);
            if eax & 1 != 0 {
                break;
            }
        }
        let travel = s.add(h.f32_at(body.wrapping_add(at)), delta);
        h.put_f32(l(0x48), travel);
        h.put_f32(body.wrapping_add(at), travel);
        let wrap = h.f32_at(def.wrapping_add(0x20c));
        let wraps = s.above(wrap, h.f32_at(K_FLOOR));
        if !last {
            h.put_f32(l(0x44), delta);
        }
        let travel = if wraps {
            let (dividend, divisor) = (h.read_u32(l(0x48)), h.read_u32(def.wrapping_add(0x20c)));
            let (r, left) = fmod(h, "wheel fmod 373b6a", dividend, divisor).await;
            eax = left;
            h.write_u32(l(0x48), r);
            h.f32_at(l(0x48))
        } else {
            zero
        };
        let below = s.above(zero, travel);
        h.put_f32(body.wrapping_add(at), travel);
        if below {
            let v = s.add(h.f32_at(def.wrapping_add(0x20c)), travel);
            h.put_f32(body.wrapping_add(at), v);
        }
    }
    eax
}
