//! The contact forces `206090` (`VEHICLE_CONTACT_FORCES`, the head of the
//! contact solver [`super::solve`]), as a typed kernel
//! (docs/engine/sim-objects/object-update-bodies-units.md, "Slice 10 body"),
//! transcribed from `h2 disasm`.
//!
//! `206090 (stack: buffer, &force, &torque) -> al`; `ret 0Ch`. The buffer
//! (`205be0`'s) holds the object at `+0`, its contact set at `+4` (the
//! vehicle's physics: anti-gravity rows at `+3c`/`+40`, friction rows at
//! `+44`/`+48`, `4ch` bytes each), the anti-gravity points from `+b4`
//! (`a8h` bytes each) and the friction contacts from `+b10` (`d8h` bytes
//! each). Both vectors start as the zero vector `[4687a4]` and take every
//! point's force and its torque about the buffer's centre (`+60`):
//!
//! | Phase | Retail | Module |
//! |---|---|---|
//! | the root velocities (`ba1d0`) and the zeroed vectors | `206090` to `206144` | here |
//! | each anti-gravity point: its velocity, the lift under the hover height (`182800`'s probe, `17c900`'s ripple), its torque | `206144` to `206772` | [`antigravity`] |
//! | the sixteen contact records (`1821d0`) | `206772` to `2067c4` | here |
//! | each friction contact: its setup (`207ab0`, Rust), the normal spring, the push on the other body (`1d1010`), the static or sliding friction, the hold records (`2078f0`), its torque | `2067c4` to `207658` | [`friction`] |
//! | the component's holds (`227990`, `2294a0`, `22a4b0`) | `207658` to `20789b` | [`hold`] |
//! | the answer: whether most contacts slid | `20789b` to the end | here |
//!
//! Every guest callee stays one [`Callout`] with the registers and stack
//! arguments retail sets (the names in [`callee`], with why each stays). The
//! contact setup `207ab0` is a Rust leaf ([`friction::setup`]): it calls
//! nothing and writes only the contact. The frame is retail's (`58ch`
//! bytes of locals and four saved registers), because the callees take
//! pointers into it: `a` below is `ESP` after the four pushes, and a retail
//! `[esp + x]` there is `a + x`. Each op runs on the game's SSE ([`Sse`]) in
//! retail's operand order, the x87 sequences on [`Fpu`]. No value lives in a
//! register across a callee: every one is reloaded from memory after it, as
//! retail does.

pub mod antigravity;
pub mod friction;
pub mod hold;

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use crate::callout::Callout;
use sim_tags::generated::layout::Vehi;

use crate::damage::guest::GuestMem;
use crate::fields::Fields;
use crate::object_core::ObjectCore;
use crate::vehicle_gather::{ContactBuffer, physics_component};
use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;

/// Bytes of the frame below the entry's `ESP`: `58ch` of locals and four
/// saved registers.
pub const FRAME_BYTES: u32 = 0x59c;

/// The guest functions the forces call.
pub mod callee {
    /// The contact forces themselves.
    pub const FORCES: u32 = 0x0020_6090;
    /// `ba1d0 (eax: object, ecx: &linear; stack: &angular)`; `ret 4`: the
    /// root velocities. Stays: the object's root through the Havok body.
    pub const ROOT_VELOCITY: u32 = 0x000b_a1d0;
    /// `17c900 (ax: channel; stack: x) -> xmm0`; `ret 4`: the periodic noise
    /// the anti-gravity lift ripples by (channel 8). Stays: it calls the
    /// CRT's `fmod` and reads the noise table.
    pub const NOISE: u32 = 0x0017_c900;
    /// `182800 (eax: &query, edx: -1, esi: the component's +9c) -> al`;
    /// `ret`: the anti-gravity point's probe (the query's point and ray at
    /// `+0` and `+c`; the hit's fraction at `+18`, its normal at `+1c`).
    /// Stays: a Havok ray cast (`30b130`).
    pub const PROBE: u32 = 0x0018_2800;
    /// `1821d0 (stack: component, set +18, records, count)`; `ret 10h`: the
    /// sixteen `3ch`-byte contact records in the frame. Stays: it walks the
    /// Havok contact points.
    pub const CONTACT_RECORDS: u32 = 0x0018_21d0;
    /// `207ab0 (eax: index, ecx: record, edx: buffer)`; `ret`: the
    /// contact's normal, material, depth and flags from its record. Rust
    /// ([`super::friction::setup`]).
    pub const CONTACT_SETUP: u32 = 0x0020_7ab0;
    /// `1d1010 (ecx: body index, edx: &impulse, esi: component)`; `ret`:
    /// the push on the other object's rigid body. Stays: a Havok impulse
    /// (`1d0dd0`).
    pub const PUSH: u32 = 0x001d_1010;
    /// `2078f0 (stack: buffer, &record, &direction, slip, rolling) -> eax`;
    /// `ret 14h`: the hold feed. Finds or creates the contact's hold record
    /// (`2264a0`, `205680`) and answers its handle, or -1.
    /// Stays: the hold pool and its effects.
    pub const HOLD_FEED: u32 = 0x0020_78f0;
    /// `2079f0 (eax: buffer; stack: index, keep)`; `ret 8`: releases the
    /// contact's hold records. Stays: the hold pool.
    pub const HOLD_RELEASE: u32 = 0x0020_79f0;
    /// `227990 (stack: hold, handle, &out, &out)`; `ret 10h`: the hold's
    /// material lookup, written into two frame words. Stays: the material
    /// tables (`dc3a0`).
    pub const HOLD_LOOKUP: u32 = 0x0022_7990;
    /// `2294a0 (ebx: hold; stack: handle, word, word)`; `ret 0Ch`: runs the
    /// hold (its effects and looping sounds). Stays: effects and sounds.
    pub const HOLD_RUN: u32 = 0x0022_94a0;
    /// `22a4b0 (edi: hold)`; `ret`: ends a hold another live record
    /// continues. Stays: effects and sounds.
    pub const HOLD_END: u32 = 0x0022_a4b0;
}

/// The guest globals and image constants the forces read.
pub mod global {
    /// The physics components' array (`+44` its data, `a0h` bytes each).
    pub const COMPONENTS: u32 = 0x0051_e9b8;
    /// The clock record's pointer (its tick rate at `+2`, step at `+4`,
    /// tick at `+8`).
    pub const CLOCK: u32 = 0x0051_0c54;
    /// The gravity's pointer (a float).
    pub const GRAVITY: u32 = 0x0051_e9c4;
    /// The hold lists' array (`+44` its data, `40h` bytes each: a count at
    /// `+2`, handles from `+4`) and the holds' array (`a0h` bytes each).
    pub const HOLD_LISTS: u32 = 0x0051_ec00;
    pub const HOLDS: u32 = 0x0051_ebfc;
    /// The zero vector's, the up vector's and the default normal's
    /// pointers.
    pub const ZERO: u32 = 0x0046_87a4;
    pub const UP: u32 = 0x0046_87bc;
    pub const NORMAL: u32 = 0x0046_87b0;
    /// The word `207ab0` stores as no material.
    pub const NO_MATERIAL: u32 = 0x0054_e898;
    /// `1.0` and `-1.0`.
    pub const ONE: u32 = 0x0045_dbc0;
    pub const MINUS_ONE: u32 = 0x0045_dbcc;
    /// The threshold the springs, pushes and directions compare with.
    pub const ZERO_SCALAR: u32 = 0x0045_dbd8;
    /// The length under which a vector counts as none.
    pub const SMALL: u32 = 0x0045_dbdc;
    /// `207ab0`'s floor under a contact's depth, and the anti-gravity
    /// band's floor.
    pub const FLOOR: u32 = 0x0045_dc70;
    /// The anti-gravity tilt's scale and dead band.
    pub const TILT: u32 = 0x0045_df80;
    pub const DEAD_BAND: u32 = 0x0045_dc68;
    /// The ripple's phase terms (`45e5d0`, `45dc84`, `44ae90`, `45e3b0`)
    /// and its depth (`45dd24`, `45de20`); `45dc84` is also the friction's
    /// `2gh` factor.
    pub const RIPPLE_SPREAD: u32 = 0x0045_e5d0;
    pub const TWO: u32 = 0x0045_dc84;
    pub const RIPPLE_RATE: u32 = 0x0044_ae90;
    pub const RIPPLE_STEP: u32 = 0x0045_e3b0;
    pub const RIPPLE_SCALE: u32 = 0x0045_dd24;
    pub const RIPPLE_BIAS: u32 = 0x0045_de20;
    /// The push's mass clamp (`45df78`, `44541c` times the step scale),
    /// half (`45dbbc`) and its floor (`45dc18`).
    pub const PUSH_HIGH: u32 = 0x0045_df78;
    pub const PUSH_LOW: u32 = 0x0044_541c;
    pub const HALF: u32 = 0x0045_dbbc;
    pub const PUSH_FLOOR: u32 = 0x0045_dc18;
    /// A hold's seconds before it renews, and its growth factor.
    pub const HOLD_SECONDS: u32 = 0x0045_dc5c;
    pub const HOLD_GROWTH: u32 = 0x0045_dff0;
}
use callee::*;
use global::*;

/// The frame and arguments every phase reads.
#[derive(Clone, Copy)]
pub struct Frame {
    /// `ESP` after the four saved registers.
    pub a: u32,
    pub buffer: u32,
    pub force: u32,
    pub torque: u32,
}

impl Frame {
    /// Retail's `[esp + o]`.
    pub fn l(&self, o: u32) -> u32 {
        self.a.wrapping_add(o)
    }
}

guest_layout::layout! {
    /// The forces' frame (`ESP` after the four saved registers), with the
    /// three arguments above it. Several slots hold one value and then
    /// another; each name below is one of them, grouped by slot.
    pub struct Locals: 0x5ac {
        /// A friction row's tread flag; the hold phase's found flag.
        TREAD tread @ 0x13: u8,
        FOUND found @ 0x13: u8,
        /// The contact's record, the push's body offset, a vector's length,
        /// the ripple's phase.
        RECORD record @ 0x14: u32,
        OFFSET offset @ 0x14: u32,
        LENGTH length @ 0x14: f32,
        PHASE phase @ 0x14: u32,
        /// One when a contact stood on moving ground.
        MOVING_GROUND moving_ground @ 0x1b: u8,
        /// The anti-gravity point or friction contact the loop is at.
        INDEX index @ 0x1c: u32,
        /// The set: the address of the definition's physics flags.
        PHYSICS_SET physics_set @ 0x20: u32,
        /// The friction row; the anti-gravity row's offset; the word the
        /// hold lookup answers.
        ROW row @ 0x24: u32,
        ROW_OFFSET row_offset @ 0x24: u32,
        /// The index of the other object's body; the slide speed; the hold
        /// list's base.
        OTHER_INDEX other_index @ 0x28: u32,
        SLIDE_SPEED slide_speed @ 0x28: f32,
        LIST_BASE list_base @ 0x28: u32,
        /// The spring's share of the hover; the count of handles this tick
        /// fed.
        SHARE share @ 0x2c: f32,
        FED fed @ 0x2c: u32,
        /// The slip past the row's limit; the anti-gravity lift; the hold
        /// list.
        SLIP slip @ 0x30: f32,
        LIFT lift @ 0x30: f32,
        LIST list @ 0x30: u32,
        /// How many contacts were processed; the anti-gravity spring.
        PROCESSED processed @ 0x34: u32,
        SPRING spring @ 0x34: f32,
        /// The sign of the slide; the lift's hover weight; the hold index.
        SIGN sign @ 0x38: f32,
        LIFT_HOVER lift_hover @ 0x38: f32,
        HOLD_INDEX hold_index @ 0x38: u32,
        /// The rest grip; the lift's radius weight; the fed handles' index.
        REST_GRIP rest_grip @ 0x3c: f32,
        LIFT_RADIUS lift_radius @ 0x3c: f32,
        FED_INDEX fed_index @ 0x3c: u32,
        /// The grip; the hover's gap; the hold's handle.
        GRIP grip @ 0x40: f32,
        GAP gap @ 0x40: f32,
        HANDLE handle @ 0x40: u32,
        /// The velocity's direction (the default normal when it has none).
        DIRECTION direction @ 0x44: [f32; 3],
        /// The object's body; the word the hold lookup answers second.
        BODY body @ 0x50: u32,
        /// The two words the hold lookup answers.
        LOOKUP_ROW lookup_row @ 0x24: u32,
        LOOKUP_BODY lookup_body @ 0x50: u32,
        /// The friction force; starts as the zero vector.
        FRICTION friction @ 0x54: [f32; 3],
        /// The velocity the friction works against.
        AGAINST against @ 0x60: [f32; 3],
        /// The sliding velocity's direction before it is made a unit.
        SLIDING sliding @ 0x6c: [f32; 3],
        /// The tangent along the contact's direction.
        TANGENT tangent @ 0x78: [f32; 3],
        /// The velocity's tangential part.
        TANGENTIAL tangential @ 0x84: [f32; 3],
        /// How many contacts held statically.
        STATIC_COUNT static_count @ 0x90: u32,
        /// The velocity along the normal; the hold's tick limit.
        ALONG along @ 0x94: f32,
        TICKS ticks @ 0x94: f32,
        /// The weight of the contact's share; the hold lists.
        WEIGHT weight @ 0x98: f32,
        LISTS lists @ 0x98: u32,
        /// The part of the velocity along the tangent.
        ALONG_TANGENT along_tangent @ 0x9c: [f32; 3],
        /// The force's components along the contact's direction.
        ALONG_DIRECTION along_direction @ 0xa8: [f32; 3],
        /// The root's linear velocity ([`callee::ROOT_VELOCITY`]'s `ecx`
        /// out).
        LINEAR linear @ 0xb4: [f32; 3],
        /// The root's angular velocity ([`callee::ROOT_VELOCITY`]'s stack
        /// out).
        ANGULAR angular @ 0xc0: [f32; 3],
        /// The physics component's record.
        COMPONENT component @ 0xcc: u32,
        /// The contact normal, copied.
        NORMAL_COPY normal_copy @ 0xd0: [f32; 3],
        /// The point on the surface the hold record takes.
        SURFACE surface @ 0xdc: [f32; 3],
        /// The anti-gravity probe's query ([`ProbeQuery`]).
        QUERY query @ 0xe8: [u8; 0x28],
        /// The push on the other object's body.
        PUSH push @ 0x110: [f32; 3],
        /// The hold record `2078f0` is fed ([`HoldRecord`]).
        HOLD_RECORD hold_record @ 0x11c: [u8; 0x40],
        /// The handles this tick fed, at most 32.
        HELD held @ 0x15c: [u32; 32],
        /// The sixteen contact records `1821d0` fills ([`ContactRecord`]).
        RECORDS records @ 0x1dc: [u8; 0x3c0],
        /// The first argument: the buffer.
        BUFFER buffer @ 0x5a0: u32,
        /// The second: where the force goes.
        FORCE_OUT force_out @ 0x5a4: u32,
        /// The third: where the torque goes.
        TORQUE_OUT torque_out @ 0x5a8: u32,
    }
}

guest_layout::layout! {
    /// The anti-gravity probe's query ([`callee::PROBE`]).
    pub struct ProbeQuery: 0x28 {
        /// The ray's start.
        POINT point @ 0x00: [f32; 3],
        /// The ray's vector.
        RAY ray @ 0x0c: [f32; 3],
        /// Where along the ray it hit.
        FRACTION fraction @ 0x18: f32,
        /// The hit's normal.
        NORMAL normal @ 0x1c: [f32; 3],
    }
}

guest_layout::layout! {
    /// One of the sixteen contact records `1821d0` fills.
    pub struct ContactRecord: 0x3c {
        /// Nonzero when the record holds a contact.
        VALID valid @ 0x00: u8,
        /// How deep the contact is.
        DEPTH depth @ 0x04: f32,
        /// The contact's material.
        MATERIAL material @ 0x08: u16,
        /// The contact's normal.
        NORMAL normal @ 0x18: [f32; 3],
        /// The other object (its component), none when static.
        OTHER other @ 0x24: u32,
        /// The index of the other object's body.
        OTHER_INDEX other_index @ 0x28: u32,
        /// Nonzero when the contact stands on moving ground.
        MOVING moving @ 0x2c: u8,
        /// The ground's velocity.
        GROUND_VELOCITY ground_velocity @ 0x30: [f32; 3],
    }
}

guest_layout::layout! {
    /// The hold record the contact forces feed the hold feed `2078f0`.
    pub struct HoldRecord: 0x40 {
        /// Zero.
        FLAG flag @ 0x00: u8,
        /// The physics component.
        COMPONENT component @ 0x04: u32,
        /// Zero.
        CLEARED cleared @ 0x08: u32,
        /// The friction row's word `+40`.
        WORD word @ 0x0c: u16,
        /// None.
        FIRST first @ 0x10: u32,
        SECOND second @ 0x14: u32,
        /// The contact's material.
        MATERIAL material @ 0x18: u16,
        /// The contact's point pushed back to the surface.
        POINT point @ 0x1c: [f32; 3],
        /// The contact's normal.
        NORMAL normal @ 0x28: [f32; 3],
        /// The contact's index.
        INDEX index @ 0x34: u32,
        /// Set for the second feed.
        AGAIN again @ 0x38: u8,
        /// None.
        NONE_A none_a @ 0x3a: u16,
        NONE_B none_b @ 0x3c: u16,
    }
}

/// `ucomiss x, 0` then `jnp` after `lahf; test ah, 44h`: exactly zero.
pub(super) fn is_zero(s: &mut Sse, x: f32) -> bool {
    s.ucmp(x, 0.0) == Some(std::cmp::Ordering::Equal)
}

/// `|x|` as retail takes it: `comiss x, 0; jb` to `0 - x`.
pub(super) fn size(s: &mut Sse, x: f32) -> f32 {
    if s.below(x, 0.0) { s.sub(0.0, x) } else { x }
}

/// Three words from `from` to `to`, read and written one by one.
pub(super) fn copy3<H: GuestMem + ?Sized>(h: &mut H, to: u32, from: u32) {
    for o in [0u32, 4, 8] {
        let v = h.read_u32(from.wrapping_add(o));
        h.write_u32(to.wrapping_add(o), v);
    }
}

/// `x += [at]` for the three floats of a vector, in retail's operand order
/// per component (`true`: the vector's own value first).
pub(super) fn accumulate<H: GuestMem + ?Sized>(h: &mut H, s: &mut Sse, to: u32, from: u32, own_first: [bool; 3]) {
    for (i, own) in own_first.into_iter().enumerate() {
        let o = 4 * i as u32;
        let (mine, theirs) = (h.f32_at(to.wrapping_add(o)), h.f32_at(from.wrapping_add(o)));
        let v = if own { s.add(mine, theirs) } else { s.add(theirs, mine) };
        h.put_f32(to.wrapping_add(o), v);
    }
}

/// `x87`: `fld [p]; fmul [p]` for three slots, summed with `faddp` in the
/// order given, `fsqrt`.
pub(super) fn length3<H: GuestMem + ?Sized>(h: &H, f: &mut Fpu, slots: [u32; 3]) {
    use x87::abi::arith_op;
    for (i, at) in slots.into_iter().enumerate() {
        let v = h.read_u32(at);
        f.ld(v);
        f.op_mem(arith_op::MUL, v);
        if i > 0 {
            f.faddp();
        }
    }
    f.sqrt();
}

/// `fst [slot]; fabs; fld [SMALL]; fcomip st, st(1); fstp st(0)`: the
/// length stored, and whether it is under `SMALL` (`ja`).
pub(super) fn small<H: GuestMem + ?Sized>(h: &mut H, f: &mut Fpu, slot: u32) -> bool {
    let v = f.store(false);
    h.write_u32(slot, v);
    f.abs();
    f.ld(h.read_u32(SMALL));
    let under = f.above();
    f.drop_top();
    under
}

/// Where a caller that is a typed kernel too enters the forces: `entry` is
/// the callee's `ESP` at its first instruction, the three words above its
/// return address its arguments, written there first as retail's pushes
/// leave them.
pub async fn pushed<H: Callout>(h: &mut H, entry: u32, args: [u32; 3]) -> u32 {
    for (i, &w) in args.iter().enumerate() {
        h.write_u32(entry.wrapping_add(4 + 4 * i as u32), w);
    }
    let [buffer, force, torque] = args;
    forces(h, entry, buffer, force, torque).await
}

/// `206090`; `entry` is the callee's `ESP` at its first instruction. The
/// answer is retail's `eax`: 1 when no contact stood on moving ground
/// (`a + 1b`), the set has friction rows, more than half the contacts
/// held statically (`a + 90` against `a + 34`) and the buffer's `+2c` is
/// above the set's `+18`; else 0.
pub async fn forces<H: Callout>(h: &mut H, entry: u32, buffer: u32, force: u32, torque: u32) -> u32 {
    let a = entry.wrapping_sub(FRAME_BYTES);
    h.enter(a);
    let fr = Frame { a, buffer, force, torque };

    // The object, its body and its physics component.
    let object = h.field(buffer, ContactBuffer::OBJECT);
    let set = h.field(buffer, ContactBuffer::PHYSICS_FLAGS);
    let body = h.body(Datum(object));
    let record = physics_component(h, h.field(body, ObjectCore::PHYSICS));
    h.set_field(a, Locals::COMPONENT, record);
    h.set_field(a, Locals::BODY, body);
    h.set_field(a, Locals::PHYSICS_SET, set);
    // The root velocities.
    h.call(
        "contact forces root velocity ba1d0",
        GuestCall::new(ROOT_VELOCITY).eax(object).ecx(Locals::LINEAR.at(a)).args([Locals::ANGULAR.at(a)]),
    )
    .await;

    // Both vectors start as the zero vector.
    let zero = h.read_u32(ZERO);
    copy3(h, force, zero);
    copy3(h, torque, zero);

    let looped = antigravity::run(h, &fr, set).await;
    // `esi`: the body, reloaded from the frame after the anti-gravity loop.
    let body = if looped { h.field(a, Locals::BODY) } else { body };

    // The contact records: every one's material word -1 first.
    h.set_field(a, Locals::STATIC_COUNT, 0);
    h.set_field(a, Locals::PROCESSED, 0);
    h.set_field(a, Locals::FED, 0);
    h.set_field(a, Locals::MOVING_GROUND, 0);
    for k in 0..16u32 {
        let record = Locals::RECORDS.at(a).wrapping_add(ContactRecord::SIZE * k);
        h.set_field(record, ContactRecord::MATERIAL, 0xffff);
    }
    let vehicle = vehicle_of(set);
    let count = h.field(vehicle, Vehi::FRICTION_POINTS_COUNT);
    if count > 0 {
        let slope = h.field(vehicle, Vehi::GROUND_MAXIMUM_SLOPE_1).to_bits();
        let handle = h.field(body, ObjectCore::PHYSICS);
        h.call(
            "contact forces records 1821d0",
            GuestCall::new(CONTACT_RECORDS).args([handle, slope, Locals::RECORDS.at(a), count as u32]),
        )
        .await;
    }
    h.set_field(a, Locals::INDEX, 0);
    if h.field(vehicle, Vehi::FRICTION_POINTS_COUNT) > 0 {
        friction::run(h, &fr).await;
    }

    hold::run(h, &fr).await;

    // The answer (after the four pops, retail's `[esp + x]` is `a + 10 + x`).
    let mut s = Sse::new();
    if h.field(a, Locals::MOVING_GROUND) != 0 {
        return 0;
    }
    let vehicle = vehicle_of(h.field(a, Locals::PHYSICS_SET));
    if h.field(vehicle, Vehi::FRICTION_POINTS_COUNT) == 0 {
        return 0;
    }
    let half = (h.field(a, Locals::PROCESSED) as i32) >> 1;
    if h.field(a, Locals::STATIC_COUNT) as i32 <= half {
        return 0;
    }
    let buffer = h.field(a, Locals::BUFFER);
    // The matrix's up axis's z against the set's `+18`.
    let upright = f32::from_bits(h.element(buffer, ContactBuffer::MATRIX, 9));
    if s.above(upright, h.field(vehicle, Vehi::GROUND_MAXIMUM_SLOPE_1)) { 1 } else { 0 }
}

/// The vehicle's definition, from the set (the address of its physics
/// flags, `+2ac`).
pub(super) fn vehicle_of(set: u32) -> u32 {
    set.wrapping_sub(Vehi::VEHICLE_PHYSICS_FLAGS.offset)
}
