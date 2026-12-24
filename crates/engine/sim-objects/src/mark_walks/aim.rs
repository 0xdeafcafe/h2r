//! `1a56c0` (`find_aim_assist_targets_recursive`), the aim assist's per-object candidate walk, as
//! an explicit work stack (docs/engine/sim-bridge/lifted-to-rust-map.md, "Marks readers").
//!
//! Retail calls itself for an object's first child and loops over its
//! siblings. Each level here is a [`Level`]; a descent pushes the parent
//! on a `Vec` that stays empty (and unallocated) while no object has a
//! child the walk descends into. The guest keeps two callees:
//! [`SHOULD_AIM_AT`] (`aim_assist_object_should_be_aimed_at`: is this object a target at all)
//! and [`COMPUTE_TARGETS`] (`aim_assist_compute_targets_from_object`: what it adds to the
//! candidate list); every test between them is Rust.
//!
//! Per object, in retail's order: the header must hold a biped, vehicle or
//! machine (`1 << kind & 0x83`, the shift count taken mod 32 as `shl` does),
//! not be marked for deletion, its body's flag bit 0 must be clear, and a
//! biped or vehicle must be less camouflaged than `1.0`. Then the object's
//! bound sphere must lie in the cone: with `e` the sphere's centre less the
//! aim point, `t = (u.y * e.y + u.z * e.z) + e.x * u.x` along the direction
//! `u`, the sphere is behind (`t < -r`) or beyond (`r + range < t`) the
//! cone, or `((r * width) * 2 + t) * t + r * r` is below `|e|^2 * scale^2`
//! (an unordered compare counts as below, every operation is one `mulss`,
//! `addss` or `subss` under the game's MXCSR, operands in retail's order).
//! A survivor is [`SHOULD_AIM_AT`]'s to accept (its answer is `al`); an
//! accepted one is handed to [`COMPUTE_TARGETS`], which answers the new
//! candidate count: `0x40` or more (signed) ends the whole walk with it,
//! else the object's first child is walked with that count, then its next
//! sibling.
//!
//! # The stack
//!
//! Retail's frame of one level is, from its entry `E`: the return address,
//! eleven arguments (`E+4` the params, `E+8` the object, ..., `E+28` the
//! count, `E+2c` the last), and below `E` five saved words. The walk keeps
//! all of its own state in [`Level`]s; the guest stack holds only what a
//! guest callee can see:
//!
//! - **Depth.** A call by the level `d` deep is entered at `E_d` less
//!   [`SAVED`] (the saved words), its arguments and its return address:
//!   [`Stack::reserve`] puts it there, `E_d` being [`NEXT_FRAME`] (`0x44`)
//!   below `E_(d-1)`. The outermost `E_0` lies below `1a54a0`'s call frame
//!   and the eleven arguments it pushes.
//! - **The flag word.** `E+28` is the `count` argument, and its low byte is
//!   the out byte [`SHOULD_AIM_AT`] writes through its fourth argument, which
//!   is that address. Retail clears the byte for every object it looks at;
//!   the word is [`COMPUTE_TARGETS`]'s third argument whole, so under the
//!   byte it holds the count the level was entered with. The walk writes the
//!   word, byte clear, just before it asks [`SHOULD_AIM_AT`], and reads it
//!   back after, for the objects that get so far. A rejected object touches no
//!   guest memory but its own.
//!
//! Not written, since nothing reads them once a callee has its own
//! arguments (retail's were dead stack): the return address and the other
//! ten arguments of each level, the saved words, and the object slot's
//! reuse as the body pointer. `1a5c00` takes no register as an input. `1a5910`
//! reads the high bytes of `eax`, `ecx` and `esi` (it writes `al`, `cl` and `si`
//! only): they are passed as retail's caller leaves them, `eax` the `a`
//! argument, `ecx` the out pointer and `esi` the direction.

use guest_layout::entry::GuestCall;
use guest_layout::object::{ObjectType, header};
use guest_layout::ObjectHeader;

use super::NONE;
use super::visit::objects_data;
use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::fields::{Fields, kind_part};
use crate::object_core::{ObjectCore, header_address};
use crate::sse::Sse;
use crate::unit_part::UnitPart;

/// `1a5910` (`aim_assist_object_should_be_aimed_at`) `(object, a, candidates, out) -> al`;
/// `ret 10`: whether `object` is a target at all. It writes `out` (zero, or its answer) and
/// answers the same in `al`. Its register inputs are `eax`, `ecx` and `esi` (the live-in table:
/// it writes only `al`, `cl` and `si`).
pub const SHOULD_AIM_AT: u32 = 0x001a_5910;
/// `1a5c00` (`aim_assist_compute_targets_from_object`) `(params, object, flags, point, direction,
/// count, b) -> eax`; `ret 1c`: the candidates `object` adds, the new count. `flags` is the
/// dword whose low byte [`SHOULD_AIM_AT`] wrote. No register is an input.
pub const COMPUTE_TARGETS: u32 = 0x001a_5c00;

/// The candidate count that ends the walk: this walk's `cmp edi, 40`, and `1a54a0`'s over its
/// objects (`0x1a5694`).
pub(super) const FULL: i32 = 0x40;
/// A unit this camouflaged or more is no target: retail loads `1.0` from
/// `0x45dbc0` (the image holds the bytes `00 00 80 3f`).
const ONE: f32 = 1.0;
/// The width factor: retail loads `2.0` from `0x45dc0c` (`00 00 00 40`).
const TWO: f32 = 2.0;

/// The arguments of `1a56c0`.
const ARGS: u32 = 11;
/// What a call pushes below its caller's frame: the arguments and the return address.
const ARGS_FRAME: u32 = 4 * ARGS + 4;
/// `push ecx`, `ebx`, `ebp`, `esi`, `edi`: what a level holds below `E`.
const SAVED: u32 = 0x14;
/// A nested level's `E` is this far below its parent's: the saved words and the call's frame.
const NEXT_FRAME: u32 = SAVED + ARGS_FRAME;

/// The kinds the walk considers, `test dl, 83h`: biped, vehicle, machine.
const CONSIDERED: u32 = bit(ObjectType::Biped) | bit(ObjectType::Vehicle) | bit(ObjectType::Machine);
/// The kinds that are units, `test dl, 3`.
const UNITS: u32 = bit(ObjectType::Biped) | bit(ObjectType::Vehicle);
/// The body flag that leaves an object out (`test byte ptr [body+4], 1`).
const LEFT_OUT: u8 = 1;

const fn bit(kind: ObjectType) -> u32 {
    1 << kind as u32
}

guest_layout::layout! {
    /// The part of `1a56c0`'s frame the guest callees see, at `E`.
    pub struct Frame: 0x2c {
        /// The `count` argument: the count the level was entered with, its
        /// low byte [`SHOULD_AIM_AT`]'s out byte.
        FLAGS flags @ 0x28: u32,
    }
}

guest_layout::layout! {
    /// A point or direction: three floats.
    pub struct Vector: 0x0c {
        /// `x`, `y`, `z`.
        COMPONENTS components @ 0x00: [f32; 3],
    }
}

/// What the walk hands down to every level unchanged: `1a56c0`'s arguments
/// but the object and the count. The floats are bits.
#[derive(Clone, Copy, Debug)]
pub(super) struct Cone {
    pub params: u32,
    pub point: u32,
    pub direction: u32,
    pub range: u32,
    pub width: u32,
    pub scale: u32,
    pub a: u32,
    pub candidates: u32,
    pub b: u32,
}

/// Where the levels' frames are: below the stack `1a54a0` makes its calls
/// at.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stack {
    /// `1a54a0`'s entry `ESP`.
    pub entry: u32,
    /// The bytes below it its calls leave alone.
    pub call_frame: u32,
}

impl Stack {
    /// `E` of the level `depth` deep: the outermost is entered with its
    /// eleven arguments and return address pushed below the call frame.
    fn frame(self, depth: u32) -> u32 {
        self.entry.wrapping_sub(self.call_frame).wrapping_sub(ARGS_FRAME).wrapping_sub(NEXT_FRAME.wrapping_mul(depth))
    }

    /// The reserve of a call made by the level `depth` deep, so that it is
    /// entered below the level's saved words and its own arguments.
    fn reserve(self, depth: u32) -> u32 {
        self.entry.wrapping_sub(self.frame(depth)).wrapping_add(SAVED)
    }
}

/// One activation of `1a56c0`.
struct Level {
    depth: u32,
    /// `E`.
    entry: u32,
    /// The `count` it was entered with.
    arg_count: u32,
    /// `edi`: the candidates so far.
    count: u32,
    /// `ebx`: the object being walked.
    handle: u32,
    /// Its body, where the child and sibling reads go through.
    body: u32,
}

/// What a level does after an object.
enum Visit {
    /// On to the next sibling.
    Sibling,
    /// Walk this child first.
    Child(u32),
    /// The count reached [`FULL`]: the walk ends.
    Full,
}

impl Level {
    fn new(stack: Stack, depth: u32, object: u32, count: u32) -> Level {
        Level { depth, entry: stack.frame(depth), arg_count: count, count, handle: object, body: 0 }
    }

    /// Moves to the next sibling (`+c` of the body, read now); with none,
    /// the count this level returns.
    fn advance<H: GuestMem>(&mut self, h: &H) -> Option<u32> {
        let next = h.field(self.body, ObjectCore::NEXT_SIBLING).0;
        if next == NONE {
            return Some(self.count);
        }
        self.handle = next;
        None
    }
}

/// `1a56c0 (params, object, point, direction, range, width, scale, a,
/// candidates, count, b) -> eax`; `ret 2c`: the candidate count after
/// `object`, its children and its siblings. `count` is the argument as the
/// caller pushed it.
pub(super) async fn candidates<H: Callout>(h: &mut H, cone: &Cone, stack: Stack, object: u32, count: u32) -> u32 {
    let mut sse = Sse::new();
    let mut parents: Vec<Level> = Vec::new();
    let mut at = Level::new(stack, 0, object, count);
    loop {
        let mut finished = match visit(h, cone, stack, &mut sse, &mut at).await {
            Visit::Child(child) => {
                let below = Level::new(stack, at.depth + 1, child, at.count);
                parents.push(std::mem::replace(&mut at, below));
                continue;
            }
            Visit::Full => Some(at.count),
            Visit::Sibling => at.advance(h),
        };
        // A level that has returned `count` hands it to its parent, which
        // ends too on a full count and otherwise goes on to its sibling.
        while let Some(count) = finished {
            let Some(parent) = parents.pop() else {
                return count;
            };
            at = parent;
            at.count = count;
            finished = if count as i32 >= FULL { Some(count) } else { at.advance(h) };
        }
    }
}

/// The object `at` stands on (`1a56d3` to `1a587a`).
async fn visit<H: Callout>(h: &mut H, cone: &Cone, stack: Stack, sse: &mut Sse, at: &mut Level) -> Visit {
    let slot = header_address(objects_data(h), at.handle);
    at.body = h.field(slot, ObjectHeader::BODY);
    if !in_reach(h, sse, cone, slot, at.body) {
        return Visit::Sibling;
    }
    // The count word with its low byte clear: the byte `1a5910` fills in.
    let flags = Frame::FLAGS.at(at.entry);
    h.write_u32(flags, at.arg_count & !0xff);
    let reserve = stack.reserve(at.depth);
    // `eax`, `ecx` and `esi` are `1a5910`'s inputs by the live-in table (it writes `al`, `cl` and
    // `si` only): retail's caller leaves them as `1a56c0` loaded them for the pushes (`1a580a`,
    // `1a580e`, `1a5812`).
    let c = GuestCall::new(SHOULD_AIM_AT)
        .eax(cone.a)
        .ecx(flags)
        .esi(cone.direction)
        .args([at.handle, cone.a, cone.candidates, flags])
        .reserve(reserve);
    if h.call("aim candidates 1a5910", c).await.eax as u8 == 0 {
        return Visit::Sibling;
    }
    let c = GuestCall::new(COMPUTE_TARGETS)
        .args([cone.params, at.handle, h.read_u32(flags), cone.point, cone.direction, at.count, cone.b])
        .reserve(reserve);
    at.count = h.call("aim candidates 1a5c00", c).await.eax;
    if at.count as i32 >= FULL {
        return Visit::Full;
    }
    match h.field(at.body, ObjectCore::FIRST_CHILD).0 {
        NONE => Visit::Sibling,
        child => Visit::Child(child),
    }
}

/// Whether the object whose header is at `slot` and body at `body` is a
/// kind the walk considers and its bound sphere is in the cone.
fn in_reach<H: GuestMem>(h: &H, sse: &mut Sse, cone: &Cone, slot: u32, body: u32) -> bool {
    let kind = 1u32.wrapping_shl(u32::from(h.field(slot, ObjectHeader::KIND)));
    if kind & CONSIDERED == 0
        || h.field(slot, ObjectHeader::FLAGS) & header::DELETE != 0
        || h.read_u8(ObjectCore::BODY_FLAGS.at(body)) & LEFT_OUT != 0
    {
        return false;
    }
    if kind & UNITS != 0 && !sse.above(ONE, h.field(kind_part(body), UnitPart::CAMO_LEVEL)) {
        return false;
    }
    let f = f32::from_bits;
    let radius = h.field(body, ObjectCore::BOUND_RADIUS);
    let [cx, cy, cz] = h.field(body, ObjectCore::BOUND_CENTER);
    let [px, py, pz] = h.field(cone.point, Vector::COMPONENTS);
    let [ux, uy, uz] = h.field(cone.direction, Vector::COMPONENTS);
    let (ey, ez, ex) = (sse.sub(cy, py), sse.sub(cz, pz), sse.sub(cx, px));
    // `t = (u.y * e.y + u.z * e.z) + e.x * u.x`, the products in retail's order.
    let (zz, yy) = (sse.mul(uz, ez), sse.mul(uy, ey));
    let (yz, xx) = (sse.add(yy, zz), sse.mul(ex, ux));
    let along = sse.add(yz, xx);
    let behind = sse.sub(0.0, radius);
    if sse.below(along, behind) {
        return false;
    }
    let far = sse.add(radius, f(cone.range));
    if sse.below(far, along) {
        return false;
    }
    // `((r * width) * 2 + t) * t + r * r`.
    let wide = sse.mul(radius, f(cone.width));
    let widened = sse.mul(wide, TWO);
    let (shifted, rr) = (sse.add(widened, along), sse.mul(radius, radius));
    let (line, scale) = (sse.mul(shifted, along), f(cone.scale));
    let reach = sse.add(line, rr);
    // `|e|^2 * scale * scale`.
    let (xx, yy, zz) = (sse.mul(ex, ex), sse.mul(ey, ey), sse.mul(ez, ez));
    let flat = sse.add(xx, yy);
    let distance = sse.add(flat, zz);
    let scaled = sse.mul(distance, scale);
    let limit = sse.mul(scaled, scale);
    !sse.below(reach, limit)
}
