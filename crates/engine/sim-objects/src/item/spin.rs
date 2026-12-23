//! The item spin `0x10d5f0` (`ITEM_SPIN`) as a typed kernel over guest
//! memory (docs/engine/sim-objects/object-update.md, "The item follow"):
//! the turn the follow applies next tick, from the angular velocity.
//!
//! The angular velocity `+94` is copied to the frame (`0x10` bytes below
//! the entry's `ESP`: the length at `+0`, the vector at `+4`), its length
//! taken on the x87 stack (53-bit sums, `fsqrt`). Not shorter than
//! `[45dbdc]` (`1e-4`): the vector is divided by the length (`divss`
//! once, then three `mulss`); longer than `[45dc70]` (`0.001`) and not held
//! by physics (`+c1` bit 0): body `+12c` bit 4 is set, the unit axis goes
//! to `+158`, and `fsin`/`fcos` of length times the step to `+164` and
//! `+168`. Otherwise bit 4 is cleared, `+164` is 0 and `+168` is 1.
//!
//! Called by the item update, the follow (both Rust, at retail's `ESP`)
//! and the impulse `0x10cf80` (a guest call into its entry). Nothing
//! reads its `eax` (the body). An x87 step the model refuses is logged as
//! a gap once and the step's result stands.

use x87::abi::{self as fp, ARITH_POP, X87Abi, arith_op, src_kind, unary_op};

use guest_layout::{DatumArray, ObjectHeader, points};

use super::{ANGULAR_VELOCITY, HELD_BY_PHYSICS, ItemPart};
use crate::damage::guest::GuestMem;
use crate::fields::{Fields, kind_part};
use crate::projectile_hit::fpu::CONTROL_WORD;
use crate::sse::Sse;

/// The frame below the entry's `ESP`.
pub const FRAME: u32 = 0x10;

/// The game time's record (`[510c54]`; the step at `+4`).
const GAME_TIME: u32 = 0x0051_0c54;
/// `[45dbdc]`, `1e-4`.
const SMALL: u32 = 0x38d1_b717;
/// `[45dc70]`, `0.001`: the slowest spin that turns.
const TURNING: u32 = 0x3a83_126f;

guest_layout::layout! {
    /// The frame of the spin, at `E-10`: the angular velocity's length and
    /// its direction (the words written one at a time, as retail does).
    struct Frame: 0x10 {
        /// The angular velocity's length.
        LENGTH length @ 0x0: u32,
        /// The direction's components, the velocity first.
        DIRECTION_X direction_x @ 0x4: u32,
        DIRECTION_Y direction_y @ 0x8: u32,
        DIRECTION_Z direction_z @ 0xc: u32,
    }
}

guest_layout::layout! {
    /// The game time's record.
    struct GameTime: 0x8 {
        /// The step, in seconds.
        STEP step @ 0x4: u32,
    }
}

/// The x87 stack of the length and the angle. A refusal is a named gap.
struct X87(X87Abi);

impl X87 {
    fn new() -> Self {
        X87(X87Abi { control: CONTROL_WORD, ..X87Abi::default() })
    }
    fn ok(&self, what: &str, code: u32) {
        if code & fp::status::MASK != fp::status::OK || self.0.status & fp::SW_ES != 0 {
            logging::gap!((), "item spin: the x87 model refuses the {what} ({code:#x}); its result stands");
        }
    }
    fn ld(&mut self, bits: u32) {
        let c = fp::ld_f32(&mut self.0, bits);
        self.ok("fld", c);
    }
    fn mul(&mut self, bits: u32) {
        let c = fp::arith(&mut self.0, arith_op::MUL, 0, src_kind::F32, u64::from(bits));
        self.ok("fmul", c);
    }
    fn faddp(&mut self) {
        let c = fp::arith(&mut self.0, arith_op::ADD | ARITH_POP, 1, src_kind::ST, 0);
        self.ok("faddp", c);
    }
    fn unary(&mut self, what: &str, op: u32) {
        let c = fp::unary(&mut self.0, op);
        self.ok(what, c);
    }
    fn dup(&mut self) {
        let c = fp::ld_st(&mut self.0, 0);
        self.ok("fld st", c);
    }
    /// `fst dword` (`pop` false) or `fstp dword`.
    fn store(&mut self, pop: bool) -> u32 {
        let (c, st) = fp::st_f32(&self.0, 0);
        self.ok("fst", c);
        fp::store_commit(&mut self.0, st.status, pop);
        st.value
    }
    /// `fcompi st, st(1)`: `st(0)` above `st(1)` (`ja`).
    fn above_pop(&mut self) -> bool {
        let flags = fp::cmp(&mut self.0, 0, src_kind::ST, 1, 1, true);
        self.ok("fcomip", flags);
        flags & (fp::EFL_CF | fp::EFL_ZF) == 0
    }
    /// `fstp st(0)`.
    fn drop_top(&mut self) {
        let c = fp::st_st(&mut self.0, 0, true);
        self.ok("fstp st", c);
    }
}

/// `0x10d5f0 (object: eax)`; `ret`. `esp` is the entry's. Its `eax`, the
/// body.
pub fn spin<H: GuestMem + ?Sized>(h: &mut H, esp: u32, object: u32) -> u32 {
    let l = esp.wrapping_sub(FRAME);
    let headers = h.field(h.read_u32(points::OBJECTS.base), DatumArray::DATA);
    let body = h.field(headers.wrapping_add((object & 0xffff).wrapping_mul(ObjectHeader::SIZE)), ObjectHeader::BODY);
    let part = kind_part(body);
    let angular = ANGULAR_VELOCITY.at(body);
    let x = h.read_u32(angular);
    h.set_field(l, Frame::DIRECTION_X, x);
    let y = h.read_u32(angular.wrapping_add(4));
    let z = h.read_u32(angular.wrapping_add(8));
    h.set_field(l, Frame::DIRECTION_Z, z);
    let mut f = X87::new();
    f.ld(h.field(l, Frame::DIRECTION_Z));
    f.mul(h.field(l, Frame::DIRECTION_Z));
    h.set_field(l, Frame::DIRECTION_Y, y);
    f.ld(h.field(l, Frame::DIRECTION_Y));
    f.mul(h.field(l, Frame::DIRECTION_Y));
    f.faddp();
    f.ld(h.field(l, Frame::DIRECTION_X));
    f.mul(h.field(l, Frame::DIRECTION_X));
    f.faddp();
    f.unary("fsqrt", unary_op::SQRT);
    let length = f.store(false);
    h.set_field(l, Frame::LENGTH, length);
    f.unary("fabs", unary_op::ABS);
    f.ld(SMALL);
    let short = f.above_pop();
    f.drop_top();
    let one = 1.0f32;
    if !short {
        let length = h.f32_at(Frame::LENGTH.at(l));
        let turning = Sse::new().above(length, f32::from_bits(TURNING));
        let inverse = Sse::new().div(one, length);
        let v = Sse::new().mul(inverse, h.f32_at(Frame::DIRECTION_X.at(l)));
        h.put_f32(Frame::DIRECTION_X.at(l), v);
        let v = Sse::new().mul(h.f32_at(Frame::DIRECTION_Y.at(l)), inverse);
        h.put_f32(Frame::DIRECTION_Y.at(l), v);
        let v = Sse::new().mul(h.f32_at(Frame::DIRECTION_Z.at(l)), inverse);
        h.put_f32(Frame::DIRECTION_Z.at(l), v);
        if turning && h.field(body, HELD_BY_PHYSICS) & 1 == 0 {
            let time = h.read_u32(GAME_TIME);
            f.ld(h.field(l, Frame::LENGTH));
            f.mul(h.field(time, GameTime::STEP));
            let flags = h.field(part, ItemPart::FLAG_BYTE) | ItemPart::TURNING;
            h.set_field(part, ItemPart::FLAG_BYTE, flags);
            let a = h.field(l, Frame::DIRECTION_X);
            f.dup();
            h.write_u32(ItemPart::AXIS.at(part), a);
            f.unary("fsin", unary_op::SIN);
            let a = h.field(l, Frame::DIRECTION_Y);
            h.write_u32(ItemPart::AXIS.at(part).wrapping_add(4), a);
            let a = h.field(l, Frame::DIRECTION_Z);
            h.write_u32(ItemPart::AXIS.at(part).wrapping_add(8), a);
            let sin = f.store(true);
            h.write_u32(ItemPart::TURN_SIN.at(part), sin);
            f.unary("fcos", unary_op::COS);
            let cos = f.store(true);
            h.write_u32(ItemPart::TURN_COS.at(part), cos);
            return body;
        }
    }
    let flags = h.field(part, ItemPart::FLAG_BYTE) & !ItemPart::TURNING;
    h.set_field(part, ItemPart::FLAG_BYTE, flags);
    h.put_f32(ItemPart::TURN_SIN.at(part), 0.0);
    h.put_f32(ItemPart::TURN_COS.at(part), one);
    body
}
