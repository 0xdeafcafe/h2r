//! The contact solver `2056e0` (`VEHICLE_CONTACT_SOLVE`, the jump table's
//! `f00d5` and the tail of every other vehicle physics type), as a typed
//! kernel (docs/engine/sim-objects/object-update-bodies-units.md,
//! "Slice 10 body"), transcribed from `h2 disasm`.
//!
//! `2056e0 (stack: object, buffer, fraction, force, torque)`; `ret 14h`.
//! The contact forces `206090` ([`super::forces`], called directly at the
//! `ESP` retail's call gives it) fill a force and a torque in the frame;
//! the force (plus `force`'s vector when it is not null) over the buffer's
//! step scale (`+6c`) and the torque (plus `torque`'s) through the rigid
//! body's rotation (its transform `[vtable + 34h]`, times the buffer's
//! matrix at `+c`, times its transpose) are added to the root velocities
//! (`ba1d0`) over the step. A positive `fraction` then damps both toward
//! zero, each push clamped by length; the impulse `b77d0` hands the new
//! velocities on, and the contact mask `+38e` takes one bit per contact.
//!
//! Every guest callee stays one [`Callout`] with the registers and stack
//! arguments retail sets (the names in [`addr`]): the root velocity
//! `ba1d0`, the rigid body's transform (a Havok virtual), the matrix
//! product `142eb0` and transpose `142b80`, and the impulse `b77d0`.
//! The frame is retail's (aligned to 16 bytes below the saved `ebp`), so a
//! callee handed a pointer into it sees what retail wrote there; `a` below
//! is `ESP` after the three saved registers, and a retail `[esp + x]` there
//! is `a + x`. Each op runs on the game's SSE ([`Sse`]) in retail's operand
//! order and the two length clamps on [`Fpu`].
//!
//! The force stays in `xmm2..xmm4` across `ba1d0`, which (with the
//! `1d09d0` and `1d0ad0` it reaches) writes only `xmm0` and `xmm1`. The
//! solver leaves `xmm3..xmm7` changed; no caller reads them before writing
//! them, so the kernel answers none of them.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use x87::abi::arith_op;

use crate::callout::Callout;
use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;

/// The guest functions and globals.
pub mod addr {
    /// The solver itself.
    pub const SOLVE: u32 = 0x0020_56e0;
    /// `206090 (stack: buffer, &force, &torque) -> al`; `ret 0Ch`: the
    /// kernel [`super::super::forces`].
    pub const FORCES: u32 = 0x0020_6090;
    /// `ba1d0 (eax: object, ecx: &linear; stack: &angular)`; `ret 4`.
    pub const ROOT_VELOCITY: u32 = 0x000b_a1d0;
    /// `142eb0 (eax: out, edx: a, ecx: b)`: the matrix product.
    pub const PRODUCT: u32 = 0x0014_2eb0;
    /// `142b80 (eax: out, ecx: in) -> eax`: the transpose.
    pub const TRANSPOSE: u32 = 0x0014_2b80;
    /// `b77d0 (esi: object, eax: &angular; stack: &linear)`; `ret 4`.
    pub const IMPULSE: u32 = 0x000b_77d0;
    /// The clock record's pointer (its step at `+4`).
    pub const CLOCK: u32 = 0x0051_0c54;
    /// The physics components' array (`+44` its data, `a0` bytes each).
    pub const COMPONENTS: u32 = 0x0051_e9b8;
    /// `1.0`.
    pub const K_ONE: u32 = 0x0045_dbc0;
    /// The squared lengths above which each damping push is clamped.
    pub const K_LINEAR_FLOOR: u32 = 0x0045_e5d8;
    pub const K_ANGULAR_FLOOR: u32 = 0x0045_e5d4;
    /// The clamped pushes' lengths.
    pub const K_LINEAR_REACH: u32 = 0x0044_56b4;
    pub const K_ANGULAR_REACH: u32 = 0x0044_56b8;
    /// The clamped linear push's third component, per unit of reach.
    pub const K_LIFT: u32 = 0x0045_dbd8;
}
use addr::*;

/// Where a caller that is a typed kernel too enters the solver: `entry` is
/// the solver's `ESP` at its first instruction, the five words above its
/// return address its arguments. They are written there first, as
/// retail's pushes leave them (the solver writes the fraction's slot).
pub async fn pushed<H: Callout>(h: &mut H, entry: u32, args: [u32; 5]) -> u32 {
    for (i, &w) in args.iter().enumerate() {
        h.write_u32(entry.wrapping_add(4 + 4 * i as u32), w);
    }
    let [object, buffer, fraction, force, torque] = args;
    solve(h, entry, object, buffer, fraction, force, torque).await
}

/// `2056e0`; `entry` is the callee's `ESP` at its first instruction. The
/// answer is the `eax` retail leaves (no caller reads it).
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub async fn solve<H: Callout>(
    h: &mut H,
    entry: u32,
    object: u32,
    buffer: u32,
    fraction: u32,
    force: u32,
    torque: u32,
) -> u32 {
    // `push ebp; mov ebp, esp; and esp, -16; sub esp, c4h`, then three
    // saved registers.
    let ebp = entry.wrapping_sub(4);
    let a = (ebp & !0xf).wrapping_sub(0xc4).wrapping_sub(0xc);
    h.enter(a);
    let l = move |o: u32| a.wrapping_add(o);
    let mut s = Sse::new();
    let mut f = Fpu::new();
    let zero = 0.0f32;

    let step = h.f32_at(h.read_u32(CLOCK).wrapping_add(4));
    let body = h.read_u32(h.header(Datum(object)).wrapping_add(8));
    let component = h.read_u32(body.wrapping_add(0xb4)) & 0xffff;
    let record = h.read_u32(h.read_u32(COMPONENTS).wrapping_add(0x44)).wrapping_add(component.wrapping_mul(0xa0));

    // The contact forces (the kernel, at the `ESP` retail's call gives it):
    // the force at `a + 18`, the torque at `a + 24`.
    h.put_f32(l(0x30), step);
    let al = super::forces::pushed(h, a.wrapping_sub(0x10), [buffer, l(0x18), l(0x24)]).await;
    let mut fraction = f32::from_bits(fraction);
    if al as u8 == 0 {
        fraction = zero;
        h.put_f32(ebp.wrapping_add(0x10), zero);
    }
    let (mut fx, mut fy, mut fz) = if force != 0 {
        let x = s.add(h.f32_at(force), h.f32_at(l(0x18)));
        let y = s.add(h.f32_at(force.wrapping_add(4)), h.f32_at(l(0x1c)));
        let z = s.add(h.f32_at(force.wrapping_add(8)), h.f32_at(l(0x20)));
        (x, y, z)
    } else {
        (h.f32_at(l(0x18)), h.f32_at(l(0x1c)), h.f32_at(l(0x20)))
    };
    if torque != 0 {
        for o in [0u32, 4, 8] {
            let v = s.add(h.f32_at(torque.wrapping_add(o)), h.f32_at(l(0x24 + o)));
            h.put_f32(l(0x24 + o), v);
        }
    }

    // The root velocities: linear at `a + 40`, angular at `a + 34`.
    h.call(
        "contact solve root velocity ba1d0",
        GuestCall::new(ROOT_VELOCITY).eax(object).ecx(l(0x40)).args([l(0x34)]),
    )
    .await;

    // The force over the buffer's step scale; the rigid body's transform at
    // `a + 70`.
    let rigid = h.read_u32(h.read_u32(h.read_u32(record.wrapping_add(0x70)).wrapping_add(0x40)).wrapping_add(0x3c));
    let vtable = h.read_u32(rigid);
    let inverse = s.div(h.f32_at(K_ONE), h.f32_at(buffer.wrapping_add(0x6c)));
    fx = s.mul(fx, inverse);
    fy = s.mul(fy, inverse);
    fz = s.mul(fz, inverse);
    h.put_f32(l(0x18), fx);
    h.put_f32(l(0x1c), fy);
    h.put_f32(l(0x20), fz);
    let transform = h.read_u32(vtable.wrapping_add(0x34));
    h.call("contact solve rigid body transform [vtable+34]", GuestCall::new(transform).ecx(rigid).args([l(0x70)]))
        .await;

    // Its rotation rows (`10h` apart) to `a + 4c`, the buffer's matrix to
    // `a + ac`; the rotation times the matrix, times the matrix's transpose.
    for (to, from) in [(0x4c, 0x70), (0x50, 0x74), (0x54, 0x78), (0x58, 0x80), (0x5c, 0x84), (0x60, 0x88), (0x64, 0x90)] {
        h.write_u32(l(to), h.read_u32(l(from)));
    }
    h.write_u32(l(0x68), h.read_u32(l(0x94)));
    for i in 0..9u32 {
        h.write_u32(l(0xac + 4 * i), h.read_u32(buffer.wrapping_add(0xc + 4 * i)));
    }
    h.write_u32(l(0x6c), h.read_u32(l(0x98)));
    h.call("contact solve product 142eb0", GuestCall::new(PRODUCT).eax(l(0x4c)).ecx(l(0x4c)).edx(l(0xac))).await;
    let r = h.call("contact solve transpose 142b80", GuestCall::new(TRANSPOSE).eax(l(0xac)).ecx(l(0xac))).await;
    h.call("contact solve product 142eb0", GuestCall::new(PRODUCT).eax(l(0x4c)).ecx(r.eax).edx(l(0x4c))).await;

    // The torque through the rotation `m` (rows at `a + 4c`), and both
    // velocities moved by the step.
    let t = [h.f32_at(l(0x24)), h.f32_at(l(0x28)), h.f32_at(l(0x2c))];
    let m: [f32; 9] = std::array::from_fn(|i| h.f32_at(l(0x4c + 4 * i as u32)));
    let r0 = {
        let p = s.mul(m[3], t[1]);
        let q = s.mul(m[6], t[2]);
        let sum = s.add(q, p);
        let p = s.mul(m[0], t[0]);
        s.add(sum, p)
    };
    let p41 = s.mul(m[4], t[1]);
    let r1 = {
        let q = s.mul(m[7], t[2]);
        let sum = s.add(q, p41);
        let p = s.mul(m[1], t[0]);
        s.add(sum, p)
    };
    let r2 = {
        let q = s.mul(m[8], t[2]);
        let p = s.mul(m[5], t[1]);
        let sum = s.add(q, p);
        let p = s.mul(m[2], t[0]);
        s.add(sum, p)
    };
    let step = h.f32_at(l(0x30));
    let ly = {
        let p = s.mul(h.f32_at(l(0x1c)), step);
        s.add(p, h.f32_at(l(0x44)))
    };
    let a0 = {
        let p = s.mul(r0, step);
        s.add(p, h.f32_at(l(0x34)))
    };
    let a2 = {
        let p = s.mul(r2, step);
        s.add(p, h.f32_at(l(0x3c)))
    };
    h.put_f32(l(0x3c), a2);
    let damp = s.above(fraction, zero);
    let lx = {
        let p = s.mul(h.f32_at(l(0x18)), step);
        s.add(p, h.f32_at(l(0x40)))
    };
    let lz = {
        let p = s.mul(h.f32_at(l(0x20)), step);
        s.add(p, h.f32_at(l(0x48)))
    };
    let a1 = {
        let p = s.mul(r1, step);
        s.add(p, h.f32_at(l(0x38)))
    };
    h.put_f32(l(0x40), lx);
    h.put_f32(l(0x44), ly);
    h.put_f32(l(0x48), lz);
    h.put_f32(l(0x34), a0);
    h.put_f32(l(0x38), a1);

    if damp {
        // The damping push, `-fraction / step` of each velocity, clamped
        // by length.
        let k = {
            let q = s.div(fraction, step);
            s.sub(zero, q)
        };
        let mut dx = s.mul(lx, k);
        let mut dy = s.mul(ly, k);
        h.put_f32(l(0x2c), zero);
        let length = {
            let yy = s.mul(dy, dy);
            let xx = s.mul(dx, dx);
            s.add(yy, xx)
        };
        let clamp = s.above(length, h.f32_at(K_LINEAR_FLOOR));
        h.put_f32(l(0x24), dx);
        h.put_f32(l(0x28), dy);
        h.put_f32(l(0x30), length);
        if clamp {
            f.ld(h.read_u32(l(0x30)));
            f.sqrt();
            f.op_mem(arith_op::DIVR, h.read_u32(K_LINEAR_REACH));
            f.ld(h.read_u32(l(0x24)));
            f.op_st(arith_op::MUL, 0, 1);
            h.write_u32(l(0x24), f.store(true));
            dx = h.f32_at(l(0x24));
            f.ld(h.read_u32(l(0x28)));
            f.op_st(arith_op::MUL, 0, 1);
            h.write_u32(l(0x28), f.store(true));
            dy = h.f32_at(l(0x28));
            f.op_mem(arith_op::MUL, h.read_u32(K_LIFT));
            h.write_u32(l(0x2c), f.store(true));
        }
        let mut e0 = s.mul(a0, k);
        let mut e2 = s.mul(h.f32_at(l(0x3c)), k);
        let mut e1 = s.mul(a1, k);
        let length = {
            let zz = s.mul(e2, e2);
            let yy = s.mul(e1, e1);
            let sum = s.add(zz, yy);
            let xx = s.mul(e0, e0);
            s.add(sum, xx)
        };
        let clamp = s.above(length, h.f32_at(K_ANGULAR_FLOOR));
        h.put_f32(l(0x18), e0);
        h.put_f32(l(0x1c), e1);
        h.put_f32(l(0x20), e2);
        h.put_f32(l(0x30), length);
        if clamp {
            f.ld(h.read_u32(l(0x30)));
            f.sqrt();
            f.op_mem(arith_op::DIVR, h.read_u32(K_ANGULAR_REACH));
            for (o, e) in [(0x18u32, &mut e0), (0x1c, &mut e1), (0x20, &mut e2)] {
                f.ld(h.read_u32(l(o)));
                f.op_st(arith_op::MUL, 0, 1);
                h.write_u32(l(o), f.store(true));
                *e = h.f32_at(l(o));
            }
            f.drop_top();
        }
        let lx = {
            let p = s.mul(dx, step);
            s.add(p, h.f32_at(l(0x40)))
        };
        h.put_f32(l(0x40), lx);
        let dz = h.f32_at(l(0x2c));
        let ly = {
            let p = s.mul(dy, step);
            s.add(p, h.f32_at(l(0x44)))
        };
        let lz = {
            let p = s.mul(dz, step);
            s.add(p, h.f32_at(l(0x48)))
        };
        let a0 = {
            let p = s.mul(e0, step);
            s.add(p, h.f32_at(l(0x34)))
        };
        let a1 = {
            let p = s.mul(e1, step);
            s.add(p, h.f32_at(l(0x38)))
        };
        let a2 = {
            let p = s.mul(e2, step);
            s.add(p, h.f32_at(l(0x3c)))
        };
        h.put_f32(l(0x44), ly);
        h.put_f32(l(0x48), lz);
        h.put_f32(l(0x34), a0);
        h.put_f32(l(0x38), a1);
        h.put_f32(l(0x3c), a2);
    }

    h.call("contact solve impulse b77d0", GuestCall::new(IMPULSE).esi(object).eax(l(0x34)).args([l(0x40)])).await;

    // The contact mask: bit `i` clear for a contact whose `+b90` byte is
    // set and `+b91` clear, set otherwise (`shl` takes the count mod 32).
    h.write_u16(body.wrapping_add(0x38e), 0);
    let mut eax = h.read_u32(buffer.wrapping_add(4));
    if h.read_u32(eax.wrapping_add(0x44)) as i32 > 0 {
        let mut i = 0u32;
        eax = buffer.wrapping_add(0xb90);
        while (i as i32) < 0x1_0000 {
            let bit = (1u32 << (i & 31)) as u16;
            let mask = h.read_u16(body.wrapping_add(0x38e));
            if h.read_u8(eax.wrapping_add(1)) == 0 && h.read_u8(eax) != 0 {
                h.write_u16(body.wrapping_add(0x38e), mask & !bit);
            } else {
                h.write_u16(body.wrapping_add(0x38e), mask | bit);
            }
            let count = h.read_u32(h.read_u32(buffer.wrapping_add(4)).wrapping_add(0x44)) as i32;
            i = i.wrapping_add(1);
            eax = eax.wrapping_add(0xd8);
            if (i as i32) >= count {
                break;
            }
        }
    }
    eax
}
