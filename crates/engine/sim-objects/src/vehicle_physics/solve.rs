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
//! arguments retail sets (the names in [`callee`]): the root velocity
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
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;
use crate::vehicle::VehiclePart;
use crate::vehicle_gather::{
    BODY_ENTRY_BODY, BODY_RIGID, ContactBuffer, FRICTION_CONTACTS, FrictionContact, PhysicsComponent, buffer_definition,
    physics_component,
};
use sim_tags::generated::layout::Vehi;

/// Shared guest entry for callers that apply an impulse directly.
pub mod addr {
    pub use super::callee::APPLY_IMPULSE as IMPULSE;
}

/// The guest functions the solver calls.
pub mod callee {
    /// The solver itself.
    pub const SOLVE: u32 = 0x0020_56e0;
    /// `206090 (stack: buffer, &force, &torque) -> al`; `ret 0Ch`: the
    /// kernel [`super::super::forces`].
    pub const FORCES: u32 = 0x0020_6090;
    /// `ba1d0 (eax: object, ecx: &linear; stack: &angular)`; `ret 4`.
    pub const ROOT_VELOCITY: u32 = 0x000b_a1d0;
    /// `142eb0 (eax: out, edx: a, ecx: b)`: the matrix product.
    pub const MATRIX_PRODUCT: u32 = 0x0014_2eb0;
    /// `142b80 (eax: out, ecx: in) -> eax`: the transpose.
    pub const MATRIX_TRANSPOSE: u32 = 0x0014_2b80;
    /// `b77d0 (esi: object, eax: &angular; stack: &linear)`; `ret 4`: hands
    /// the new velocities on.
    pub const APPLY_IMPULSE: u32 = 0x000b_77d0;
}

/// The guest globals and image constants the solver reads.
pub mod global {
    /// The clock record's pointer (its step at `+4`).
    pub const CLOCK: u32 = 0x0051_0c54;
    /// `1.0`.
    pub const ONE: u32 = 0x0045_dbc0;
    /// The squared length above which the damping push on the linear
    /// velocity is clamped.
    pub const LINEAR_PUSH_LIMIT: u32 = 0x0045_e5d8;
    /// The same for the angular velocity.
    pub const ANGULAR_PUSH_LIMIT: u32 = 0x0045_e5d4;
    /// The length the clamped linear push is brought to.
    pub const LINEAR_PUSH_REACH: u32 = 0x0044_56b4;
    /// The length the clamped angular push is brought to.
    pub const ANGULAR_PUSH_REACH: u32 = 0x0044_56b8;
    /// The clamped linear push's third component, per unit of reach.
    pub const LINEAR_PUSH_LIFT: u32 = 0x0045_dbd8;
}
use callee::*;
use global::*;

guest_layout::layout! {
    /// The solver's frame (`ESP` after the three saved registers, aligned
    /// to 16 bytes below the saved `ebp`). Several slots hold one value and
    /// then another; each name is one of them.
    pub struct Frame: 0xd0 {
        /// The contact forces' force, then it over the step scale.
        FORCE force @ 0x18: [f32; 3],
        /// The damping push on the angular velocity.
        ANGULAR_PUSH angular_push @ 0x18: [f32; 3],
        /// The contact forces' torque.
        TORQUE torque @ 0x24: [f32; 3],
        /// The damping push on the linear velocity.
        LINEAR_PUSH linear_push @ 0x24: [f32; 3],
        /// A tick's seconds, then the squared length of a push.
        STEP step @ 0x30: f32,
        LENGTH length @ 0x30: f32,
        /// The root's angular velocity ([`callee::ROOT_VELOCITY`]'s stack
        /// out).
        ANGULAR angular @ 0x34: [f32; 3],
        /// The root's linear velocity ([`callee::ROOT_VELOCITY`]'s `ecx`
        /// out).
        LINEAR linear @ 0x40: [f32; 3],
        /// The rigid body's rotation, packed to nine floats.
        ROTATION rotation @ 0x4c: [f32; 9],
        /// The rigid body's transform: three rows of a vector and a pad.
        TRANSFORM transform @ 0x70: [f32; 12],
        /// The buffer's matrix basis, copied.
        BASIS basis @ 0xac: [f32; 9],
    }
}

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
    let mut s = Sse::new();
    let mut f = Fpu::new();
    let zero = 0.0f32;

    let step = h.f32_at(h.read_u32(CLOCK).wrapping_add(4));
    let body = h.body(Datum(object));
    let part = kind_part(body);
    let handle = h.field(body, ObjectCore::PHYSICS);
    let record = physics_component(h, handle);

    // The contact forces (the kernel, at the `ESP` retail's call gives it):
    // the force and the torque in the frame.
    h.set_field(a, Frame::STEP, step);
    let al = super::forces::pushed(h, a.wrapping_sub(0x10), [buffer, Frame::FORCE.at(a), Frame::TORQUE.at(a)]).await;
    let mut fraction = f32::from_bits(fraction);
    if al as u8 == 0 {
        fraction = zero;
        // The fraction's stack slot.
        h.put_f32(entry.wrapping_add(0xc), zero);
    }
    let [mut fx, mut fy, mut fz] = if force != 0 {
        let x = s.add(h.f32_at(force), h.element(a, Frame::FORCE, 0));
        let y = s.add(h.f32_at(force.wrapping_add(4)), h.element(a, Frame::FORCE, 1));
        let z = s.add(h.f32_at(force.wrapping_add(8)), h.element(a, Frame::FORCE, 2));
        [x, y, z]
    } else {
        [0, 1, 2].map(|k| h.element(a, Frame::FORCE, k))
    };
    if torque != 0 {
        for k in 0..3 {
            let v = s.add(h.f32_at(torque.wrapping_add(4 * k)), h.element(a, Frame::TORQUE, k));
            h.set_element(a, Frame::TORQUE, k, v);
        }
    }

    // The root velocities.
    h.call(
        "contact solve root velocity ba1d0",
        GuestCall::new(ROOT_VELOCITY).eax(object).ecx(Frame::LINEAR.at(a)).args([Frame::ANGULAR.at(a)]),
    )
    .await;

    // The force over the buffer's step scale; the rigid body's transform.
    let bodies = h.read_u32(h.field(record, PhysicsComponent::BODIES).wrapping_add(BODY_ENTRY_BODY));
    let rigid = h.read_u32(bodies.wrapping_add(BODY_RIGID));
    let vtable = h.read_u32(rigid);
    let inverse = s.div(h.f32_at(ONE), h.field(buffer, ContactBuffer::MASS));
    fx = s.mul(fx, inverse);
    fy = s.mul(fy, inverse);
    fz = s.mul(fz, inverse);
    h.set_element(a, Frame::FORCE, 0, fx);
    h.set_element(a, Frame::FORCE, 1, fy);
    h.set_element(a, Frame::FORCE, 2, fz);
    let transform = h.read_u32(vtable.wrapping_add(0x34));
    h.call(
        "contact solve rigid body transform [vtable+34]",
        GuestCall::new(transform).ecx(rigid).args([Frame::TRANSFORM.at(a)]),
    )
    .await;

    // Its rotation rows (`10h` apart) packed into `ROTATION`, the buffer's
    // basis into `BASIS`; the rotation times the basis, times the basis's
    // transpose.
    for (to, from) in [(0, 0), (1, 1), (2, 2), (3, 4), (4, 5), (5, 6), (6, 8), (7, 9)] {
        let v = h.element(a, Frame::TRANSFORM, from);
        h.set_element(a, Frame::ROTATION, to, v);
    }
    for i in 0..9u32 {
        let v = h.element(buffer, ContactBuffer::MATRIX, 1 + i);
        h.set_element(a, Frame::BASIS, i, f32::from_bits(v));
    }
    let v = h.element(a, Frame::TRANSFORM, 10);
    h.set_element(a, Frame::ROTATION, 8, v);
    h.call(
        "contact solve product 142eb0",
        GuestCall::new(MATRIX_PRODUCT).eax(Frame::ROTATION.at(a)).ecx(Frame::ROTATION.at(a)).edx(Frame::BASIS.at(a)),
    )
    .await;
    let r = h
        .call(
            "contact solve transpose 142b80",
            GuestCall::new(MATRIX_TRANSPOSE).eax(Frame::BASIS.at(a)).ecx(Frame::BASIS.at(a)),
        )
        .await;
    h.call(
        "contact solve product 142eb0",
        GuestCall::new(MATRIX_PRODUCT).eax(Frame::ROTATION.at(a)).ecx(r.eax).edx(Frame::ROTATION.at(a)),
    )
    .await;

    // The torque through the rotation `m`, and both velocities moved by the
    // step.
    let t = [0, 1, 2].map(|k| h.element(a, Frame::TORQUE, k));
    let m: [f32; 9] = std::array::from_fn(|i| h.element(a, Frame::ROTATION, i as u32));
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
    let step = h.field(a, Frame::STEP);
    let ly = {
        let p = s.mul(h.element(a, Frame::FORCE, 1), step);
        s.add(p, h.element(a, Frame::LINEAR, 1))
    };
    let a0 = {
        let p = s.mul(r0, step);
        s.add(p, h.element(a, Frame::ANGULAR, 0))
    };
    let a2 = {
        let p = s.mul(r2, step);
        s.add(p, h.element(a, Frame::ANGULAR, 2))
    };
    h.set_element(a, Frame::ANGULAR, 2, a2);
    let damp = s.above(fraction, zero);
    let lx = {
        let p = s.mul(h.element(a, Frame::FORCE, 0), step);
        s.add(p, h.element(a, Frame::LINEAR, 0))
    };
    let lz = {
        let p = s.mul(h.element(a, Frame::FORCE, 2), step);
        s.add(p, h.element(a, Frame::LINEAR, 2))
    };
    let a1 = {
        let p = s.mul(r1, step);
        s.add(p, h.element(a, Frame::ANGULAR, 1))
    };
    h.set_element(a, Frame::LINEAR, 0, lx);
    h.set_element(a, Frame::LINEAR, 1, ly);
    h.set_element(a, Frame::LINEAR, 2, lz);
    h.set_element(a, Frame::ANGULAR, 0, a0);
    h.set_element(a, Frame::ANGULAR, 1, a1);

    if damp {
        // The damping push, `-fraction / step` of each velocity, clamped
        // by length.
        let k = {
            let q = s.div(fraction, step);
            s.sub(zero, q)
        };
        let mut dx = s.mul(lx, k);
        let mut dy = s.mul(ly, k);
        h.set_element(a, Frame::LINEAR_PUSH, 2, zero);
        let length = {
            let yy = s.mul(dy, dy);
            let xx = s.mul(dx, dx);
            s.add(yy, xx)
        };
        let clamp = s.above(length, h.f32_at(LINEAR_PUSH_LIMIT));
        h.set_element(a, Frame::LINEAR_PUSH, 0, dx);
        h.set_element(a, Frame::LINEAR_PUSH, 1, dy);
        h.set_field(a, Frame::LENGTH, length);
        if clamp {
            f.ld(h.field(a, Frame::LENGTH).to_bits());
            f.sqrt();
            f.op_mem(arith_op::DIVR, h.read_u32(LINEAR_PUSH_REACH));
            f.ld(h.element(a, Frame::LINEAR_PUSH, 0).to_bits());
            f.op_st(arith_op::MUL, 0, 1);
            h.set_element(a, Frame::LINEAR_PUSH, 0, f32::from_bits(f.store(true)));
            dx = h.element(a, Frame::LINEAR_PUSH, 0);
            f.ld(h.element(a, Frame::LINEAR_PUSH, 1).to_bits());
            f.op_st(arith_op::MUL, 0, 1);
            h.set_element(a, Frame::LINEAR_PUSH, 1, f32::from_bits(f.store(true)));
            dy = h.element(a, Frame::LINEAR_PUSH, 1);
            f.op_mem(arith_op::MUL, h.read_u32(LINEAR_PUSH_LIFT));
            h.set_element(a, Frame::LINEAR_PUSH, 2, f32::from_bits(f.store(true)));
        }
        let mut e0 = s.mul(a0, k);
        let mut e2 = s.mul(h.element(a, Frame::ANGULAR, 2), k);
        let mut e1 = s.mul(a1, k);
        let length = {
            let zz = s.mul(e2, e2);
            let yy = s.mul(e1, e1);
            let sum = s.add(zz, yy);
            let xx = s.mul(e0, e0);
            s.add(sum, xx)
        };
        let clamp = s.above(length, h.f32_at(ANGULAR_PUSH_LIMIT));
        h.set_element(a, Frame::ANGULAR_PUSH, 0, e0);
        h.set_element(a, Frame::ANGULAR_PUSH, 1, e1);
        h.set_element(a, Frame::ANGULAR_PUSH, 2, e2);
        h.set_field(a, Frame::LENGTH, length);
        if clamp {
            f.ld(h.field(a, Frame::LENGTH).to_bits());
            f.sqrt();
            f.op_mem(arith_op::DIVR, h.read_u32(ANGULAR_PUSH_REACH));
            for (k, e) in [(0u32, &mut e0), (1, &mut e1), (2, &mut e2)] {
                f.ld(h.element(a, Frame::ANGULAR_PUSH, k).to_bits());
                f.op_st(arith_op::MUL, 0, 1);
                h.set_element(a, Frame::ANGULAR_PUSH, k, f32::from_bits(f.store(true)));
                *e = h.element(a, Frame::ANGULAR_PUSH, k);
            }
            f.drop_top();
        }
        let lx = {
            let p = s.mul(dx, step);
            s.add(p, h.element(a, Frame::LINEAR, 0))
        };
        h.set_element(a, Frame::LINEAR, 0, lx);
        let dz = h.element(a, Frame::LINEAR_PUSH, 2);
        let ly = {
            let p = s.mul(dy, step);
            s.add(p, h.element(a, Frame::LINEAR, 1))
        };
        let lz = {
            let p = s.mul(dz, step);
            s.add(p, h.element(a, Frame::LINEAR, 2))
        };
        let a0 = {
            let p = s.mul(e0, step);
            s.add(p, h.element(a, Frame::ANGULAR, 0))
        };
        let a1 = {
            let p = s.mul(e1, step);
            s.add(p, h.element(a, Frame::ANGULAR, 1))
        };
        let a2 = {
            let p = s.mul(e2, step);
            s.add(p, h.element(a, Frame::ANGULAR, 2))
        };
        h.set_element(a, Frame::LINEAR, 1, ly);
        h.set_element(a, Frame::LINEAR, 2, lz);
        h.set_element(a, Frame::ANGULAR, 0, a0);
        h.set_element(a, Frame::ANGULAR, 1, a1);
        h.set_element(a, Frame::ANGULAR, 2, a2);
    }

    h.call(
        "contact solve impulse b77d0",
        GuestCall::new(APPLY_IMPULSE).esi(object).eax(Frame::ANGULAR.at(a)).args([Frame::LINEAR.at(a)]),
    )
    .await;

    // The contact mask: bit `i` clear for a contact that pressed without
    // sliding, set otherwise (`shl` takes the count mod 32).
    h.set_field(part, VehiclePart::CONTACT_MASK, 0);
    let contacts = |h: &H| h.field(buffer_definition(h, buffer), Vehi::FRICTION_POINTS_COUNT);
    let mut eax = h.field(buffer, ContactBuffer::PHYSICS_FLAGS);
    if contacts(h) > 0 {
        let mut i = 0u32;
        let mut contact = buffer.wrapping_add(FRICTION_CONTACTS);
        eax = FrictionContact::PRESSED.at(contact);
        while (i as i32) < 0x1_0000 {
            let bit = (1u32 << (i & 31)) as u16;
            let mask = h.field(part, VehiclePart::CONTACT_MASK);
            if h.field(contact, FrictionContact::SLIDING) == 0 && h.field(contact, FrictionContact::PRESSED) != 0 {
                h.set_field(part, VehiclePart::CONTACT_MASK, mask & !bit);
            } else {
                h.set_field(part, VehiclePart::CONTACT_MASK, mask | bit);
            }
            let count = contacts(h);
            i = i.wrapping_add(1);
            contact = contact.wrapping_add(FrictionContact::SIZE);
            eax = FrictionContact::PRESSED.at(contact);
            if i as i32 >= count {
                break;
            }
        }
    }
    eax
}
